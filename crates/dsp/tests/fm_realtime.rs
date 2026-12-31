//! **The FM synthesiser does not allocate on the audio thread**, and says what
//! it costs.
//!
//! Its own binary, because it installs a counting global allocator. Every
//! preset is played with chords, bends, the wheel, the pedal and each note's
//! own expression, and every knob is turned from inside the callback.
//!
//! The cost is a table and a limit that always runs; `applause-dsp` is optimised
//! in every build, so the table means something as it is:
//!
//! ```text
//! cargo test -p applause-dsp --test fm_realtime -- --nocapture --test-threads=1
//! ```
//!
//! What the same operators cost written down plainly, one sample of one at a
//! time, is measured where that is kept, in `src/fm/tests.rs`.

#[path = "measure/clock.rs"]
mod clock;

use applause_dsp::fm::params::{self, cell, env, knob, op, OPS};
use applause_dsp::fm::{board, dest, presets, source, FmSynth};
use applause_dsp::parts::wide::Path;
use applause_dsp::parts::{pace, tables};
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

#[test]
fn process_allocates_nothing_whatever_it_is_asked_to_do() {
    let mut s = FmSynth::new();
    s.prepare(RATE, BLOCK);
    let watch = s.watch().unwrap();
    watch.look(true, 0);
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
    for (n, preset) in presets().iter().enumerate() {
        let ((), report) = count_allocs(|| {
            for info in params::all() {
                s.set_param(info.id, info.default);
            }
            for &(id, v) in &preset.sets {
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
        assert_eq!(report.count, 0, "{} allocated {report:?}", preset.name);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", preset.name);
    }
    assert!(watch.written() > 0);
}

/// What goes at the speed of sound, to everywhere there is.
#[test]
fn nor_does_what_moves_anything_at_the_speed_of_sound() {
    let mut s = FmSynth::new();
    s.prepare(RATE, BLOCK);
    let mut all = typical();
    all.push((params::lfo(1) + params::lfo::RATE, 700.0));
    all.push((params::lfo(2) + params::lfo::SYNC, pace::NOTE));
    for (id, v) in all {
        s.set_param(id, v);
    }
    let b = board();
    let chord = [36, 48, 55, 60, 64, 67, 72, 79].map(|n| on(u32::from(n), n));
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let quick: Vec<usize> = (source::OP..=source::FILTER)
        .chain([source::LFO + 1, source::LFO + 2])
        .collect();
    let ((), report) = count_allocs(|| {
        s.process(&mut l, &mut r, &chord);
        for to in 0..b.dests.len() {
            let n = (to % params::SLOTS) as u32;
            let by = |k: usize| quick[(to + k) % quick.len()] as f32;
            for (id, v) in [
                (b.source(n), by(0)),
                (b.dest(n), to as f32),
                (b.amount(n), 0.3),
            ] {
                s.turn(id, v);
            }
            if let Some(via) = b.via(n) {
                s.turn(via, if to % 3 == 0 { by(3) } else { 0.0 });
            }
            s.process(&mut l, &mut r, if to % 20 == 0 { &chord } else { &[] });
        }
    });
    assert_eq!(report.count, 0, "{report:?}");
    assert!(l.iter().chain(&r).all(|x| x.is_finite()));
}

/// So many voices of these, held for a second: what a block costs as a share of
/// the time it lasts, the least of a few, and how slow the machine was.
fn share(sets: &[(u32, f32)], voices: u8, path: Path) -> (f64, f64) {
    let mut s = FmSynth::new().on(path);
    for &(id, v) in sets {
        s.set_param(id, v);
    }
    s.prepare(RATE, BLOCK);
    let chord: Vec<NoteEvent> = (0..voices).map(|k| on(k.into(), 36 + 3 * k)).collect();
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    s.process(&mut l, &mut r, &chord);
    let blocks = RATE as usize / BLOCK;
    let (best, slow) = clock::least(5, || {
        let start = clock::now();
        for _ in 0..blocks {
            s.process(&mut l, &mut r, &[]);
        }
        start.elapsed().as_secs_f64()
    });
    (
        100.0 * best / (blocks * BLOCK) as f64 * f64::from(RATE),
        slow,
    )
}

/// All eight operators going for good, each with a turn at the mix.
fn eight() -> Vec<(u32, f32)> {
    let mut sets = vec![(cell(0, 1), 0.0)];
    for n in 0..OPS {
        let envelope = op(n, knob::ENVELOPE);
        sets.extend([
            (op(n, knob::OUTPUT), 0.6),
            (op(n, knob::COARSE), (1 + n) as f32),
            (envelope + env::MIDDLE, 1.0),
            (envelope + env::SUSTAIN, 1.0),
        ]);
    }
    sets
}

/// What somebody would really play: four pairs, one of them fed back, three
/// slots at work and the filter on.
fn typical() -> Vec<(u32, f32)> {
    let mut sets = eight();
    for n in 0..4 {
        sets.push((cell(2 * n, 2 * n + 1), 0.4));
        sets.push((op(2 * n + 1, knob::OUTPUT), 0.0));
    }
    sets.extend([
        (cell(7, 7), 0.3),
        (params::FILTER, 1.0),
        (params::CUTOFF, 5_000.0),
        (params::FILTER_ENV, 1.0),
    ]);
    for (n, from, to) in [
        (0, source::VELOCITY, dest::DEPTH),
        (1, source::LFO + 1, dest::PAN),
        (2, source::WHEEL, dest::CELLS + 1),
    ] {
        let b = board();
        sets.extend([
            (b.source(n), from as f32),
            (b.dest(n), to as f32),
            (b.amount(n), 0.2),
        ]);
    }
    sets
}

fn add(sets: &[(u32, f32)], more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    [sets, more].concat()
}

#[test]
fn what_it_costs() {
    let waves = |sets: &[(u32, f32)]| {
        let one = |n: usize| {
            (
                op(n, knob::WAVE),
                (1 + 3 * n % (tables::LIST.len() - 1)) as f32,
            )
        };
        add(sets, &std::array::from_fn::<_, OPS, _>(one))
    };
    // The three slots of a typical sound at the speed of sound.
    let quick = |sets: &[(u32, f32)]| {
        let to = [
            dest::CUTOFF,
            dest::op(dest::OP_PITCH, 0),
            dest::op(dest::OP_PHASE, 2),
        ];
        let slots = to.iter().enumerate().flat_map(|(n, to)| {
            let (n, b) = (n as u32, board());
            let from = (source::OP + 3 + 2 * n as usize) as f32;
            [
                (b.source(n), from),
                (b.dest(n), *to as f32),
                (b.amount(n), 0.2),
            ]
        });
        add(sets, &slots.collect::<Vec<_>>())
    };
    let all: Vec<(u32, f32)> = (0..64).map(|k| (cell(k / 8, k % 8), 0.1)).collect();
    let cases = [
        ("the sound it begins with, 8 voices", 8, vec![], 5.0),
        ("eight sines, 8 voices", 8, eight(), 5.0),
        ("eight sines, 16 voices", 16, eight(), 8.0),
        ("eight tables, 16 voices", 16, waves(&eight()), 16.0),
        ("a typical sound, 8 voices", 8, typical(), 6.0),
        (
            "the same without its filter",
            8,
            add(&typical(), &[(params::FILTER, 0.0)]),
            5.0,
        ),
        ("a typical sound, 16 voices", 16, typical(), 11.0),
        (
            "the same, its slots at the speed of sound",
            16,
            quick(&typical()),
            13.0,
        ),
        (
            "a typical one of tables, 16 voices",
            16,
            waves(&typical()),
            20.0,
        ),
        (
            "a typical sound, four copies, 16 voices",
            16,
            add(&typical(), &[(params::COPIES, 4.0)]),
            30.0,
        ),
        (
            "everybody pushes everybody, 16 voices",
            16,
            add(&eight(), &all),
            16.0,
        ),
        ("the same of tables", 16, waves(&add(&eight(), &all)), 30.0),
        (
            "a typical sound, best quality, 16 voices",
            16,
            add(&typical(), &[(params::QUALITY, 2.0)]),
            22.0,
        ),
        (
            "a typical sound, eco, 16 voices",
            16,
            add(&typical(), &[(params::QUALITY, 0.0)]),
            7.0,
        ),
    ];
    let mut wrong = Vec::new();
    println!("% of a core at 48 kHz, 256 frames, by {:?}", Path::best());
    for (name, voices, sets, most) in cases {
        let (share, slow) = share(&sets, voices, Path::best());
        println!("{name:44} {share:5.2}  (the machine {slow:.2} times slow)");
        // The limits are for the widest path, and with room.
        if Path::best() == Path::Avx2 && share > 1.5 * most * slow {
            wrong.push((name, share));
        }
    }
    for path in Path::all() {
        let (share, _) = share(&typical(), 16, path);
        println!("a typical sound, 16 voices, by {path:?}: {share:.2}");
    }
    let (idle, slow) = share(&eight(), 0, Path::best());
    println!("no notes: {idle:.3}");
    assert!(idle < 0.2 * slow, "{idle} with nothing to do");
    assert!(wrong.is_empty(), "{wrong:?}");
}
