//! **Sounds of a kit that are had apart**: with the rest they are what the kit was, to the
//! sample, however long the blocks are and however fast it runs inside.

use applause_dsp_shared as _;

use std::sync::Arc;

use applause_dsp::drums::{param, DrumMachine, Slot};
use applause_dsp::oversampled::Oversampled;
use applause_dsp::sampler::levels::Owned;
use applause_dsp::sampler::map::{Info, Map, Zone};
use applause_dsp::sampler::params::param as p;
use applause_dsp::sampler::synth::Sampler;
use applause_plugin::{NoteEvent, Outs, Plugin, Recording};

const RATE: f32 = 48_000.0;
const LONG: usize = 24_000;

/// What is played when, in samples.
const TUNE: [(usize, u8); 6] = [(0, 36), (3_000, 42), (6_000, 38), (6_000, 42), (9_100, 46), (12_345, 42)];

/// The whole, and each of `outs`, left and right one after the other.
fn play(kit: &mut dyn Plugin, outs: &[u16], block: usize) -> Vec<Vec<f32>> {
    let mut all = vec![Vec::new(); outs.len() + 1];
    let mut at = 0;
    while at < LONG {
        let n = block.min(LONG - at);
        let here = TUNE.iter().filter(|(t, _)| (at..at + n).contains(t));
        let notes: Vec<NoteEvent> = here
            .map(|&(t, pitch)| NoteEvent::On {
                frame: (t - at) as u32,
                pitch,
                velocity: 0.9,
                channel: 0,
            })
            .collect();
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        let mut to: Vec<[Vec<f32>; 2]> = outs.iter().map(|_| [vec![0.0; n], vec![0.0; n]]).collect();
        kit.process_outs(&mut l, &mut r, &notes, &mut Outs::new(outs, &mut to));
        all[0].extend(l.iter().chain(&r));
        for (all, [l, r]) in all[1..].iter_mut().zip(&to) {
            all.extend(l.iter().chain(r));
        }
        at += n;
    }
    all
}

fn loud(x: &[f32]) -> f32 {
    (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt()
}

/// That `outs` and the rest are the whole, and none of them nothing.
fn adds_up(make: impl Fn() -> Box<dyn Plugin>, outs: &[u16], what: &str) {
    for block in [512, 97] {
        let whole = play(&mut *make(), &[], block).remove(0);
        let parts = play(&mut *make(), outs, block);
        for (k, part) in parts.iter().enumerate() {
            assert!(loud(part) > 1e-3, "{what}: {k} is silent");
        }
        let off = |i: usize| parts.iter().map(|p| p[i]).sum::<f32>() - whole[i];
        let most = (0..whole.len()).map(|i| off(i).abs()).fold(0.0, f32::max);
        assert!(most < 2e-5, "{what} in {block}s: {most} off");
    }
}

fn drums(sets: &[(u32, f32)]) -> Box<dyn Plugin> {
    let mut kit = DrumMachine::new();
    sets.iter().for_each(|(id, v)| kit.set_param(*id, *v));
    kit.prepare(RATE, 512);
    Box::new(kit)
}

/// Three pads, each a note of its own.
fn pads(sets: &[(u32, f32)]) -> Box<dyn Plugin> {
    let sound = |hz: f32| -> Option<Arc<dyn Recording>> {
        let one = |i: usize| {
            let t = i as f32 / RATE;
            (t * hz * std::f32::consts::TAU).sin() * (-t * 9.0).exp() * 0.4
        };
        Some(Arc::new(Owned { channels: vec![(0..20_000).map(one).collect()], rate: RATE }))
    };
    let keys = [36u8, 42, 38, 46];
    let info = Info { name: String::new(), rate: RATE as u32, frames: 20_000 };
    let zone = |(k, key): (usize, &u8)| Zone {
        id: k as u16,
        sound: k as u16,
        root: *key,
        low: *key,
        high: *key,
        ..Zone::default()
    };
    let map = Map {
        sounds: vec![info; 4],
        zones: keys.iter().enumerate().map(zone).collect(),
        ..Map::default()
    };
    let mut s = Sampler::new();
    s.prepare(RATE, 512);
    sets.iter().for_each(|(id, v)| s.set_param(*id, *v));
    let desk = s.takes_state().unwrap();
    desk.put_sounds(&[110.0, 300.0, 500.0, 900.0].map(sound));
    desk.put_state(Some(&map.to_bytes()));
    Box::new(s)
}

const DRUMS: [u16; 2] = [Slot::Snare as u16, Slot::ClosedHat as u16];

#[test]
fn a_kit_apart_is_the_kit() {
    adds_up(|| drums(&[]), &DRUMS, "a machine");
    adds_up(|| drums(&[(param::VOLUME, -7.0)]), &DRUMS, "a quieter one");
    // One of struck drums, whose microphones hear all of it still.
    let kits = DrumMachine::new().params().swap_remove(param::KIT as usize).choices;
    let (kit, name) = kits.iter().find(|k| k.1 == "Studio").expect("it is there");
    let plain = [(param::KIT, *kit), (param::DRIVE, -100.0), (param::GLUE, -100.0)];
    adds_up(|| drums(&plain), &DRUMS, name);
}

#[test]
fn a_sampler_apart_is_the_sampler() {
    adds_up(|| pads(&[]), &[38, 42], "pads");
    adds_up(|| pads(&[(p::VOLUME, -9.0), (p::PAN, 0.4)]), &[38, 42], "to one side");
}

#[test]
fn and_so_it_is_where_it_runs_faster_inside() {
    let faster = |inner: Box<dyn Plugin>| -> Box<dyn Plugin> {
        let mut fast = Oversampled::new(inner, 2, RATE);
        fast.prepare(RATE, 512);
        Box::new(fast)
    };
    adds_up(|| faster(drums(&[])), &DRUMS, "a kit at twice the rate");
}
