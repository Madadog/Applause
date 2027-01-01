//! **The sampler's window with notes in it**, as pictures: one recording, many,
//! pads and a cut-up loop. The recordings are made here.

mod rig;

use applause_studio_shared as _;

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

use applause_model::plugin::BuiltinId;
use applause_session::sampler::map::{Looped, Map};
use applause_session::sampler::matrix::{Dest, Source};
use applause_session::sampler::params::{param as p, NOTE};
use applause_session::samples::Place;
use applause_studio::faces::sampler::Page;
use applause_studio::theme::Theme;

use egui_kittest::kittest::Queryable;
use rig::{Rig, CHORDS, DRUMS};

const RATE: u32 = 48_000;

fn wav(path: &Path, x: &[f32]) {
    let data: Vec<u8> = x.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut out = b"RIFF".to_vec();
    out.extend((36 + data.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([3u16, 1].iter().flat_map(|x| x.to_le_bytes()));
    out.extend([RATE, 4 * RATE].iter().flat_map(|x| x.to_le_bytes()));
    out.extend([4u16, 32].iter().flat_map(|x| x.to_le_bytes()));
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    std::fs::write(path, out).unwrap();
}

/// A few partials that die one after another.
fn string(hz: f64, seconds: f64) -> Vec<f32> {
    let n = (seconds * f64::from(RATE)) as usize;
    let at = |i: usize| {
        let t = i as f64 / f64::from(RATE);
        let all = (1..9).map(|k| {
            let k = f64::from(k);
            (TAU * hz * k * t).sin() / k * (-t * (0.6 + 0.8 * k)).exp()
        });
        let come = (t * 60.0).min(1.0);
        (0.4 * come * all.sum::<f64>()) as f32
    };
    (0..n).map(at).collect()
}

/// Two bars of hits, some low, some of noise.
fn beat() -> Vec<f32> {
    const HITS: [(f64, f64, f64); 11] = [
        (0.0, 0.9, 0.0),
        (0.25, 0.25, 1.0),
        (0.5, 0.6, 0.8),
        (0.75, 0.25, 1.0),
        (0.875, 0.7, 0.0),
        (1.0, 0.8, 0.0),
        (1.25, 0.25, 1.0),
        (1.5, 0.65, 0.8),
        (1.625, 0.2, 0.9),
        (1.75, 0.3, 1.0),
        (1.875, 0.4, 0.8),
    ];
    let mut seed = 1u32;
    (0..2 * RATE as usize)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f64::from(seed) / f64::from(u32::MAX) * 2.0 - 1.0;
            let t = i as f64 / f64::from(RATE);
            let sum: f64 = (HITS.iter())
                .filter(|h| t >= h.0)
                .map(|(from, loud, rough)| {
                    let t = t - from;
                    let low = (TAU * 55.0 * t).sin() * (-t * 12.0).exp();
                    loud * (rough * noise * (-t * 28.0).exp() + (1.0 - rough) * low)
                })
                .sum();
            sum as f32
        })
        .collect()
}

struct Shoot(egui_kittest::SnapshotResults);

impl Shoot {
    fn take(&mut self, name: &str, rig: &mut Rig) {
        rig.picture();
        // Four of them are kept; the rest are looked at when asked for.
        let kept = !name.starts_with("look-");
        if kept || std::env::var_os("LOOK").is_some() {
            self.0
                .add(rig.h.try_snapshot(format!("face-sampler-{name}")));
        }
    }
}

fn change(rig: &mut Rig, how: impl FnOnce(&mut Map)) {
    let id = rig.processor;
    let session = &mut rig.h.state_mut().session;
    let mut patch = session.patch(id).expect("it has one");
    let mut map = Map::from_bytes(patch.state.as_deref().unwrap()).unwrap();
    how(&mut map);
    patch.state = Some(map.to_bytes().into());
    session.load_patch(id, patch);
}

#[test]
fn the_sampler_with_notes_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, x: &[f32]| -> PathBuf {
        let path = dir.path().join(format!("{name}.wav"));
        wav(&path, x);
        path
    };
    let mut shoot = Shoot(egui_kittest::SnapshotResults::new());
    let one = file("Nylon A3", &string(220.0, 2.5));
    let harp: Vec<PathBuf> = ["C2", "G2", "C3", "G3", "C4", "G4", "C5"]
        .iter()
        .enumerate()
        .flat_map(|(n, key)| {
            let hz = 65.4 * (n as f64 * 7.0 / 12.0).exp2();
            ["soft", "hard"].map(|v| file(&format!("Harp {key} {v}"), &string(hz, 0.8)))
        })
        .collect();
    let drums: Vec<PathBuf> = [
        "Kick",
        "Rim",
        "Snare",
        "Clap",
        "Hat closed",
        "Tom low",
        "Hat open",
        "Ride",
    ]
    .iter()
    .map(|n| file(n, &string(150.0, 0.3)))
    .collect();
    let beat = file("Beat 120", &beat());

    // Nothing in it yet.
    let mut rig = Rig::playing(CHORDS, BuiltinId::Sampler, &[(p::MATRIX, 0.0)], Theme::Dark);
    shoot.take("look-empty", &mut rig);

    // One recording, with its loop and a filter.
    let sets = [
        (p::FILTER, 2.0),
        (p::CUTOFF, 1_800.0),
        (p::RESONANCE, 6.0),
        (p::ENV_CUTOFF, 1.5),
        (p::ATTACK, 0.02),
        (p::RELEASE, 0.6),
        (p::LENGTH, 2.0),
        (p::RECORDED, 96.0),
    ];
    let mut rig = Rig::playing(CHORDS, BuiltinId::Sampler, &sets, Theme::Dark);
    let session = &mut rig.h.state_mut().session;
    session.sample(CHORDS, &[one.clone()], Place::Anew).unwrap();
    change(&mut rig, |m| {
        let z = &mut m.zones[0];
        z.looped = Looped::Forward;
        (z.loop_start, z.loop_end, z.cross) = (60_000, 96_000, 12_000);
    });
    rig.play(2.6);
    shoot.take("simple", &mut rig);
    let id = rig.processor;
    for (tab, name) in [(1, "look-envelope"), (2, "look-lfo")] {
        rig.h.state_mut().faces.state(id).sampler.mover = tab;
        shoot.take(name, &mut rig);
    }

    // The same with what goes at the speed of sound in it.
    let first = p::MATRIX + 3;
    let quick = [
        (p::FILTER, 2.0),
        (p::CUTOFF, 1_800.0),
        (p::lfo(0, p::LFO_TIME), NOTE as f32),
        (first, Source::Lfo1 as u8 as f32),
        (first + 1, Dest::Pitch as u8 as f32),
        (first + 2, 0.1),
        (first + 3, Source::Sound as u8 as f32),
        (first + 4, Dest::Cutoff as u8 as f32),
        (first + 5, 0.4),
        (first + 6, Source::Filtered as u8 as f32),
        (first + 7, Dest::Volume as u8 as f32),
        (first + 8, 0.3),
    ];
    let mut rig = Rig::playing(CHORDS, BuiltinId::Sampler, &quick, Theme::Dark);
    let session = &mut rig.h.state_mut().session;
    session.sample(CHORDS, &[one.clone()], Place::Anew).unwrap();
    let id = rig.processor;
    rig.h.state_mut().faces.state(id).sampler.mover = 2;
    rig.play(2.6);
    shoot.take("look-quick", &mut rig);

    // Two layers across the keys.
    let mut rig = Rig::playing(CHORDS, BuiltinId::Sampler, &[], Theme::Light);
    let session = &mut rig.h.state_mut().session;
    session.sample(CHORDS, &harp, Place::Anew).unwrap();
    change(&mut rig, |m| {
        for z in &mut m.zones {
            z.high = (z.high + 4).min(127);
            z.fade[1] = 4;
        }
    });
    let id = rig.processor;
    let state = &mut rig.h.state_mut().faces.state(id).sampler;
    state.page = Page::Zone;
    state.picked = vec![6];
    rig.play(2.6);
    shoot.take("zones", &mut rig);
    rig.h.state_mut().faces.state(id).sampler.page = Page::Group;
    shoot.take("look-group", &mut rig);
    rig.h.state_mut().faces.state(id).sampler.page = Page::Sound;
    shoot.take("look-sound", &mut rig);

    // A kit, just after a hit.
    let mut rig = Rig::playing(DRUMS, BuiltinId::Sampler, &[], Theme::Dark);
    let session = &mut rig.h.state_mut().session;
    session.sample(DRUMS, &drums, Place::Keys(36)).unwrap();
    let id = rig.processor;
    let state = &mut rig.h.state_mut().faces.state(id).sampler;
    state.page = Page::Zone;
    state.picked = vec![2];
    rig.play(2.5);
    shoot.take("pads", &mut rig);

    // A loop, cut up.
    let mut rig = Rig::playing(DRUMS, BuiltinId::Sampler, &[], Theme::Light);
    let session = &mut rig.h.state_mut().session;
    session.sample(DRUMS, &[beat.clone()], Place::Anew).unwrap();
    rig.h.run_steps(3);
    for name in ["Slices view", "Cut where something is struck"] {
        rig.h.get_by_label(name).click();
        rig.h.run_steps(3);
    }
    rig.h.event(egui::Event::PointerGone);
    let id = rig.processor;
    let state = &mut rig.h.state_mut().faces.state(id).sampler;
    state.page = Page::Zone;
    state.picked = vec![2];
    rig.play(2.5);
    shoot.take("slices", &mut rig);
}
