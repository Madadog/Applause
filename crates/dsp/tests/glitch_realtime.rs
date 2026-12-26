//! The glitch and granular effects **on the audio thread**: whatever is played,
//! turned, drawn or told while they run, nothing is allocated, and what comes
//! out is a number. And what they cost.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

mod measure;
#[path = "measure/song.rs"]
mod song;

use applause_dsp::effects::glitch::pattern::{Pattern, STEPS};
use applause_dsp::effects::glitch::treat::Kind;
use applause_dsp::effects::{glitch, granular};
use applause_plugin::BuiltinId;
use measure::{noise, paced};
use song::Song;

struct Counting;

thread_local! {
    static COUNT: Cell<Option<usize>> = const { Cell::new(None) };
}

fn count() {
    COUNT.with(|c| c.set(c.get().map(|n| n + 1)));
}

// SAFETY: every call goes straight to the system's own.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count();
        System.dealloc(at, layout)
    }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        System.realloc(at, layout, size)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// How often `work` asks for memory or gives some back.
fn allocations(work: impl FnOnce()) -> usize {
    COUNT.with(|c| c.set(Some(0)));
    work();
    COUNT.with(|c| c.take()).unwrap_or(0)
}

fn wild(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 / (1 << 24) as f32
}

#[test]
fn nothing_is_allocated_whatever_happens() {
    for id in [BuiltinId::Glitch, BuiltinId::Granular] {
        let mut p = applause_dsp::make(id);
        p.prepare(48_000.0, 512);
        let infos = p.params();
        let state = p.takes_state();
        let watch = p.watch().unwrap();
        watch.look(true, 0);
        let mut song = Song::at(48_000.0, 143.0);
        song.tempos.push((7.0, 88.0));
        song.loops = Some((1.3, 9.0));
        let n = 48_000 * 20;
        let x = noise(n, 0.5);
        let (mut l, mut r) = (x.clone(), x);
        let mut seed = 7;
        // Everything the host does besides is its own business: what is counted
        // is what the processor does.
        let mut total = 0;
        let sizes = [512, 64, 1, 333, 128];
        song.play_with(&mut *p, 0, &mut l, &mut r, &sizes, &mut |p, at| {
            let info = &infos[(wild(&mut seed) * infos.len() as f32) as usize];
            let to = info.min + (info.max - info.min) * wild(&mut seed);
            if at % 7 == 0 {
                if let Some(state) = &state {
                    let mut pattern = Pattern::empty();
                    for n in 0..STEPS {
                        let kind = Kind::at((wild(&mut seed) * 16.0) as usize);
                        pattern.set(n, kind, wild(&mut seed));
                        pattern.steps[n].tied = wild(&mut seed) < 0.2;
                        pattern.lane[n] = wild(&mut seed) * 2.0 - 1.0;
                    }
                    state.put_state(Some(&pattern.to_bytes()));
                }
            }
            let side = [wild(&mut seed); 512];
            total += allocations(|| {
                p.turn(info.id, to);
                p.set_param(info.id, f32::NAN);
                p.set_sidechain(&side);
            });
        });
        assert_eq!(total, 0, "{id:?} while it is set");
        assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{id:?}");
        let most = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(most < 200.0, "{id:?} went to {most}");
    }
}

#[test]
fn nor_while_it_plays() {
    for id in [BuiltinId::Glitch, BuiltinId::Granular] {
        for preset in applause_dsp::shelf::presets(id) {
            let mut p = applause_dsp::make(id);
            p.prepare(48_000.0, 512);
            preset.sets.iter().for_each(|&(id, v)| p.set_param(id, v));
            if let Some(state) = p.takes_state() {
                state.put_state(preset.state.as_deref());
            }
            let watch = p.watch().unwrap();
            watch.look(true, 0);
            let x = noise(48_000 * 6, 0.5);
            let (mut l, mut r) = (x.clone(), x);
            let count = allocations(|| {
                for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
                    p.process(l, r, &[]);
                }
            });
            assert_eq!(count, 0, "{id:?}, {}", preset.name);
        }
    }
}

#[test]
fn they_cost_little() {
    use glitch::params::param as g;
    use granular::params::param as c;
    let mut all: Vec<(u32, f32)> = (Kind::ALL.iter().skip(1))
        .map(|k| (g::weight(*k), 1.0))
        .collect();
    all.extend([(g::DENSITY, 1.0), (g::CHOP, 6.0), (g::TONE, 0.4)]);
    let one = |kind: Kind| {
        let mut sets: Vec<(u32, f32)> = (Kind::ALL.iter().skip(1))
            .map(|k| (g::weight(*k), (*k == kind) as u8 as f32))
            .collect();
        sets.extend([(g::DENSITY, 1.0), (g::AMOUNT, 1.0), (g::VARY, 0.0)]);
        sets
    };
    let cloud = |size: f32, pitch: f32| {
        vec![
            (c::SIZE, size),
            (c::DENSITY, 400.0),
            (c::PITCH, pitch),
            (c::SPRAY, 1.0),
        ]
    };
    let mut busy = cloud(500.0, 7.0);
    busy.extend([(c::SMEAR, 0.8), (c::LOW_CUT, 100.0), (c::HIGH_CUT, 5e3)]);
    let (glitch, grains) = (BuiltinId::Glitch, BuiltinId::Granular);
    let mut over = Vec::new();
    // What each may take: nanoseconds a sample, at the pace of a machine that
    // is not busy.
    for (id, name, sets, most) in [
        (glitch, "nothing", vec![(g::DENSITY, 0.0)], 12.0),
        (glitch, "everything", all, 90.0),
        (glitch, "reverse", one(Kind::Reverse), 60.0),
        (glitch, "spin back", one(Kind::SpinBack), 90.0),
        (glitch, "pitch", one(Kind::Pitch), 90.0),
        (glitch, "filter", one(Kind::Filter), 70.0),
        (grains, "as it comes", vec![], 90.0),
        (grains, "sixty grains", cloud(500.0, 0.0), 500.0),
        (grains, "and an octave up", cloud(500.0, 12.0), 500.0),
        (grains, "and all the rest", busy, 650.0),
    ] {
        let mut p = applause_dsp::make(id);
        p.prepare(48_000.0, 512);
        sets.iter().for_each(|&(id, v)| p.set_param(id, v));
        let (took, slow) = paced(&mut *p, &noise(48_000, 0.3));
        println!("{id:?}, {name}: {took:.0} ns a sample, {slow:.2} times slower than it is");
        if took > most * slow.max(1.0) {
            over.push((name, took));
        }
    }
    assert!(over.is_empty(), "{over:?}");
}
