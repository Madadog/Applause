//! **The wavetable synthesiser does not allocate on the audio thread**, and says
//! what it costs.
//!
//! Its own binary, because it installs a counting global allocator. Every preset
//! is played with chords, bends, the wheel, the pedal and each note's own
//! expression, every knob is turned from inside the callback, and tables and
//! drawings are handed over while it plays.
//!
//! The cost is a table and a limit that always runs; `applause-dsp` is optimised
//! in every build, so the table means something as it is:
//!
//! ```text
//! cargo test -p applause-dsp --test wavetable_realtime -- --nocapture --test-threads=1
//! ```

#[path = "measure/clock.rs"]
mod clock;

use std::sync::Arc;

use applause_dsp::fm::FmSynth;
use applause_dsp::parts::wide::Path;
use applause_dsp::synth::PolySynth;
use applause_dsp::wavetable::own::{Own, Table};
use applause_dsp::wavetable::params::{self, cell, filter, knob, lfo, osc, side, Kind, Module};
use applause_dsp::wavetable::{board, dest, presets, rack, source, tables, WavetableSynth};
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

fn cc(controller: u8, value: u8) -> NoteEvent {
    NoteEvent::Cc {
        frame: 7,
        controller,
        value,
        channel: 0,
    }
}

/// The presets, and each module, filter and effect by itself, as there may be
/// one that no preset has.
fn sounds() -> Vec<(String, Vec<(u32, f32)>)> {
    let mut all: Vec<_> = presets().iter().map(|p| (p.name.to_string(), p.sets.clone())).collect();
    for m in Module::ALL {
        let copies = (osc(0, knob::COPIES), 5.0);
        all.push((format!("{m:?}"), vec![(osc(0, knob::MODULE), m as u8 as f32), copies]));
    }
    for (n, k) in Kind::ALL.into_iter().enumerate() {
        all.push((k.name().into(), vec![(filter(n % 2, side::KIND), n as f32), (osc(0, knob::TO), (n % 2) as f32)]));
    }
    let every = (0..rack::UNITS).map(|n| (rack::unit(n), 1.0));
    all.push(("every effect".into(), every.collect()));
    all
}

#[test]
fn process_allocates_nothing_whatever_it_is_asked_to_do() {
    let mut s = WavetableSynth::new();
    s.prepare(RATE, BLOCK);
    let watch = s.watch().unwrap();
    watch.look(true, 0);
    let desk = s.takes_state().unwrap();
    let mut own = Own::default();
    own.tables[1] = Some(Arc::new(Table::from_built_in(tables::FIRST + 7)));
    let state = own.to_bytes();
    let chord = [36, 48, 55, 60, 64, 67, 72, 79, 84, 91].map(|n| on(u32::from(n), n));
    let more: Vec<NoteEvent> = (0..10).map(|k| on(k * 5, 40 + 3 * k as u8)).collect();
    let up = (0..128).map(|pitch| NoteEvent::Off { frame: 0, pitch, channel: 0 });
    let release: Vec<NoteEvent> = up.chain([cc(64, 0)]).collect();
    let own = |which, value| NoteEvent::Expression {
        frame: 200,
        pitch: 60,
        which,
        value,
    };
    let bends = [
        NoteEvent::PitchBend {
            frame: 3,
            value: 5_000,
            channel: 0,
        },
        NoteEvent::ChannelPressure {
            frame: 9,
            value: 90,
            channel: 0,
        },
        own(NoteExpr::Tuning, 1.5),
        own(NoteExpr::Modulation, 0.7),
    ];
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    for (n, (name, sets)) in sounds().iter().enumerate() {
        // Handed over from another thread, as it always is.
        desk.put_state((n % 3 > 0).then_some(&state[..]));
        let ((), report) = count_allocs(|| {
            for info in params::all() {
                s.set_param(info.id, info.default);
            }
            for &(id, v) in sets {
                s.set_param(id, v);
            }
            s.set_param(params::QUALITY, (n % 3) as f32);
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
            for info in params::all() {
                s.turn(info.id, info.max);
                s.turn(info.id, info.min);
            }
            s.process(&mut l, &mut r, &chord);
            for info in params::all() {
                s.set_param(info.id, info.max);
                s.set_param(info.id, info.default);
            }
            s.process(&mut l, &mut r, &release);
            s.all_notes_off();
            for _ in 0..20 {
                s.process(&mut l, &mut r, &[]);
            }
        });
        assert_eq!(report.count, 0, "{name} allocated {report:?}");
        assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{name}");
    }
    assert!(watch.written() > 0);
}

/// So many voices held for a second: what a block costs as a share of the time
/// it lasts, the least of a few, and how slow the machine was.
fn share(s: &mut dyn Plugin, voices: u8) -> (f64, f64) {
    s.prepare(RATE, BLOCK);
    let chord: Vec<NoteEvent> = (0..voices).map(|k| on(k.into(), 36 + 3 * k)).collect();
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    s.process(&mut l, &mut r, &chord);
    let blocks = RATE as usize / BLOCK / 2;
    let (best, slow) = clock::least(7, || {
        let start = clock::now();
        for _ in 0..blocks {
            s.process(&mut l, &mut r, &[]);
        }
        start.elapsed().as_secs_f64()
    });
    (100.0 * best / (blocks * BLOCK) as f64 * f64::from(RATE), slow)
}

fn set(sets: &[(u32, f32)], path: Path) -> WavetableSynth {
    let mut s = WavetableSynth::new().on(path);
    for &(id, v) in sets {
        s.set_param(id, v);
    }
    s
}

fn add(sets: &[(u32, f32)], more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    [sets, more].concat()
}

fn slot(n: u32, from: usize, to: usize, amount: f32) -> [(u32, f32); 3] {
    let b = board();
    [(b.source(n), from as f32), (b.dest(n), to as f32), (b.amount(n), amount)]
}

/// Three tables, and a filter for each side of the balance.
fn three() -> Vec<(u32, f32)> {
    let mut sets = vec![
        (filter(0, side::KIND), Kind::Low24 as u8 as f32),
        (filter(0, side::CUTOFF), 3_000.0),
        (filter(1, side::KIND), Kind::Ladder as u8 as f32),
        (filter(1, side::CUTOFF), 1_500.0),
        (osc(1, knob::TO), 1.0),
        (osc(2, knob::TO), 0.5),
    ];
    for n in 0..3 {
        sets.extend([
            (osc(n, knob::ON), 1.0),
            (osc(n, knob::TABLE), (6 + 11 * n) as f32),
            (osc(n, knob::POSITION), 0.3 + 0.2 * n as f32),
            (osc(n, knob::FINE), 5.0 * n as f32),
        ]);
    }
    sets.extend(slot(0, source::ENV + 1, dest::filter(0, dest::CUTOFF), 0.3));
    sets.extend(slot(1, source::LFO, dest::own(0, Module::Table), 0.2));
    sets.extend(slot(2, source::VELOCITY, dest::filter(1, dest::CUTOFF), 0.2));
    sets
}

fn copies(n: f32) -> [(u32, f32); 3] {
    [0, 1, 2].map(|o| (osc(o, knob::COPIES), n))
}

/// Everything there is, at work.
fn everything() -> Vec<(u32, f32)> {
    let mut sets = add(&three(), &copies(3.0));
    sets.extend([
        (osc(0, knob::WARP_A), 1.0),
        (osc(0, knob::AMOUNT_A), 0.4),
        (osc(1, knob::MODULE), 2.0),
        (osc(2, knob::MODULE), 1.0),
        (osc(2, knob::SYNC), 0.3),
        (cell(0, 1), 0.2),
        (cell(1, 2), 0.2),
        (cell(2, 2), 0.1),
        (cell(3, 0), 0.2),
        (params::SUB, 1.0),
        (params::NOISE, 1.0),
        (params::SERIES, 0.5),
        (params::DRIFT, 0.3),
        (params::VIBRATO, 0.2),
        (params::MOST_VOICES, 16.0),
    ]);
    sets.extend((0..rack::UNITS).map(|n| (rack::unit(n), 1.0)));
    for n in 0..4 {
        sets.push((lfo(n as usize), (n % 8) as f32));
    }
    for n in 3..24 {
        let to = [dest::osc(1, dest::OSC_PITCH), dest::PAN, dest::CELLS + 1, dest::osc(2, dest::LEVEL)];
        sets.extend(slot(n, 1 + n as usize % 12, to[n as usize % 4], 0.02));
    }
    sets
}

#[test]
fn what_it_costs() {
    let one = vec![(osc(0, knob::TABLE), 6.0), (osc(0, knob::POSITION), 0.3)];
    let quality = |q: f32| (params::QUALITY, q);
    let cases = [
        ("one oscillator, 8 voices", 8, one.clone(), 2.0),
        ("three and two filters, 8 voices", 8, three(), 6.0),
        ("the same, seven copies of each", 8, add(&three(), &copies(7.0)), 12.0),
        ("the same, sixteen copies of each", 8, add(&three(), &copies(16.0)), 26.0),
        ("everything on, 16 voices", 16, everything(), 30.0),
        ("three and two filters, eco", 8, add(&three(), &[quality(0.0)]), 4.0),
        ("three and two filters, best", 8, add(&three(), &[quality(2.0)]), 11.0),
    ];
    let mut wrong = Vec::new();
    println!("% of a core at 48 kHz, 256 frames, by {:?}", Path::best());
    for (name, voices, sets, most) in cases {
        let (share, slow) = share(&mut set(&sets, Path::best()), voices);
        println!("{name:40} {share:5.2}  (the machine {slow:.2} times slow)");
        // The limits are for the widest path, and with room.
        if Path::best() == Path::Avx2 && share > 1.3 * most * slow {
            wrong.push((name, share));
        }
    }
    for (name, voices, s) in [
        ("the poly synth, 8 voices", 8, Box::new(PolySynth::new()) as Box<dyn Plugin>),
        ("the poly synth, 16 voices", 16, Box::new(PolySynth::new())),
        ("the FM synth, 8 voices", 8, Box::new(FmSynth::new())),
        ("the FM synth, 16 voices", 16, Box::new(FmSynth::new())),
    ] {
        let mut s = s;
        println!("{name:40} {:5.2}", share(s.as_mut(), voices).0);
    }
    for path in Path::all() {
        let (share, _) = share(&mut set(&add(&three(), &copies(7.0)), path), 8);
        println!("seven copies of three, by {path:?}: {share:.2}");
    }
    let (idle, slow) = share(&mut set(&everything(), Path::best()), 0);
    println!("no notes: {idle:.3}");
    assert!(idle < 0.3 * slow, "{idle} with nothing to do");
    assert!(wrong.is_empty(), "{wrong:?}");
}
