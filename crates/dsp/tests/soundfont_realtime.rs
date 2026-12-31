//! **The SoundFont player does not allocate on the audio thread.**
//!
//! Its own binary, because it installs a counting global allocator. Everything
//! a session can do to a running player is done inside the measurement: notes
//! past the voice count (so voices are stolen), every voicing mode with glide,
//! the pedal, bend, wheel and pressure, a program change, and every parameter
//! moved — which is what automation does, from inside the callback. So is a bank
//! that asks for whatever it can of a key's velocity.

use applause_audio_file::soundfont::testing::{Bank as Written, Sample, Zone};
use applause_dsp::soundfont::{testing, Bank, SoundFontPlayer};
use applause_plugin::{NoteEvent, Plugin};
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

fn off(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame, pitch, channel: 0 }
}

fn cc(frame: u32, controller: u8, value: u8) -> NoteEvent {
    NoteEvent::Cc {
        frame,
        controller,
        value,
        channel: 0,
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
            channel: 0,
        },
        cc(60, 1, 90),
        NoteEvent::ChannelPressure {
            frame: 70,
            value: 100,
            channel: 0,
        },
        NoteEvent::ProgramChange {
            frame: 80,
            program: 5,
            channel: 0,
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

#[test]
fn whatever_a_bank_asks_for_is_played_and_nothing_is_allocated() {
    const CUTOFF: u16 = 8;
    let mut bank = Written {
        name: "Asking",
        samples: vec![Sample::sine("Sine", 8_000, 80.0)],
        instruments: vec![(
            "Sine",
            vec![Zone::all(&[(CUTOFF, 9_000)]), Zone::of(0, &[])],
        )],
        presets: vec![(0, 0, "Sine", vec![Zone::of(0, &[])])],
        ..Written::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bank.sf2");
    for to in 0..70 {
        for amount in [i16::MIN, -1, 1, i16::MAX] {
            // Many a time over: each from another curve is one of its own.
            let codes = [
                0x002, 0x102, 0x202, 0x302, 0x402, 0x502, 0x802, 0xc02, 0x003,
            ];
            let mods = codes.map(|code| [code, to, amount as u16, 0]);
            bank.instruments[0].1[0].mods = mods.to_vec();
            bank.presets[0].3[0].mods = mods.to_vec();
            bank.write(&path).unwrap();
            let mut p = SoundFontPlayer::new(Bank::read(&path).unwrap().into());
            p.prepare(48_000.0, 2_048);
            let (mut l, mut r) = (vec![0.0; 2_048], vec![0.0; 2_048]);
            for velocity in [0.01, 0.6, 1.0] {
                let on = NoteEvent::On {
                    frame: 0,
                    pitch: 70,
                    velocity,
                    channel: 0,
                };
                let ((), report) = count_allocs(|| p.process(&mut l, &mut r, &[on]));
                assert_eq!(report.count, 0, "{to} by {amount}: {report}");
                let most = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
                // A filter that rings at 96 dB is as loud as it says.
                assert!(most.is_finite(), "{to} by {amount}");
            }
        }
    }
}

/// What a voice costs in each of the ways it can be busy, in nanoseconds a sample.
/// Run by hand, optimised: the table in `notes/reading.md` is from here.
#[test]
#[ignore = "a table, not a test"]
fn what_a_voice_costs() {
    use applause_dsp::soundfont::param::*;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bank.sf2");
    testing::basic(&path).unwrap();
    let up = |keys: f32| [(TRANSPOSE_MODE, 1.0), (TRANSPOSE, keys)];
    let cases: [(&str, &[(u32, f32)]); 6] = [
        ("as it comes", &[]),
        ("no filter", &[(FILTER_MODE, 0.0)]),
        ("24 dB filter", &[(FILTER_MODE, 2.0), (CUTOFF, 900.0)]),
        ("Eco", &[(QUALITY, 0.0)]),
        ("an octave up", &up(12.0)),
        ("two octaves up", &up(24.0)),
    ];
    for (name, sets) in cases {
        let mut p = SoundFontPlayer::open(&path).unwrap();
        p.prepare(48_000.0, 256);
        for (id, value) in sets {
            p.set_param(*id, *value);
        }
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        let chord: Vec<NoteEvent> = (0..12).map(|k| on(0, 54 + k)).collect();
        p.process(&mut l, &mut r, &chord);
        let voices = p.voices_active();
        let mut least = f64::MAX;
        for _ in 0..2_000 {
            let begun = std::time::Instant::now();
            p.process(&mut l, &mut r, &[]);
            least = least.min(begun.elapsed().as_secs_f64());
        }
        assert_eq!(p.voices_active(), voices);
        println!("{name:15} {:5.1}", least * 1e9 / (256 * voices) as f64);
    }
}
