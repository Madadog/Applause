//! **Chains of effects**: what comes of them on a sound, and how one is chosen,
//! kept for another song and thrown away.

use applause_studio_shared as _;

use applause_session::{Config, Session};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::plugin::{PluginCommand, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_studio::chains::{made, Library, MADE};
use applause_studio::fixture::Shape;
use applause_studio::intent::Intent;
use applause_studio::{app, App};
use applause_time::MusicalTime;
use egui::Key;
use egui_kittest::{kittest::Queryable, Harness};

const T: TrackId = TrackId(1);
/// Four seconds at 120.
const END: MusicalTime = MusicalTime(MusicalTime::BEAT.0 * 8);
const RATE: f32 = 48_000.0;

/// What one of these would be on: something like a voice, drums, a bass, a guitar or
/// all of it.
fn sound(of: &str) -> Vec<f32> {
    let mut x = 7u32;
    let mut noise = move || {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 8) as f32 / (1 << 23) as f32 - 1.0
    };
    let saw = |t: f32, hz: f32, top: usize| -> f32 {
        let each = (1..=top).filter(|k| *k as f32 * hz < 16_000.0);
        each.map(|k| (std::f32::consts::TAU * hz * k as f32 * t).sin() / k as f32).sum()
    };
    (0..(4.0 * RATE) as usize)
        .map(|i| {
            let t = i as f32 / RATE;
            let hit = |every: f32, after: f32, dies: f32| {
                let t = (t - after).rem_euclid(every);
                (-t / dies).exp() * (t * 800.0).min(1.0)
            };
            let word = (1.0 - (t * 2.0).fract()).min(0.7) * ((t * 2.0).fract() * 12.0).min(1.0);
            let voice = 0.13 * word * saw(t, 180.0, 20);
            let kick = (std::f32::consts::TAU * 55.0 * t).sin() * hit(0.5, 0.0, 0.09);
            let drums = 0.5 * kick + 0.3 * noise() * hit(1.0, 0.5, 0.06);
            let bass = 0.16 * saw(t, 55.0, 12) * hit(0.5, 0.0, 0.5);
            let keys = 0.08 * hit(1.0, 0.0, 0.8) * (saw(t, 220.0, 8) + saw(t, 277.0, 8) + saw(t, 330.0, 8));
            match of {
                "Voice" => voice,
                "Drums" => drums,
                "Bass" => bass,
                "Guitars and Keys" | "Effects" => keys,
                _ => 0.6 * (voice + drums + bass + keys),
            }
        })
        .collect()
}

/// How loud the last three seconds are, in decibels, and the highest peak.
fn level(l: &[f32], r: &[f32]) -> (f32, f32) {
    let all = || l.iter().skip(RATE as usize).chain(r.iter().skip(RATE as usize));
    let mean = all().map(|x| x * x).sum::<f32>() / all().count() as f32;
    (10.0 * mean.log10(), all().fold(0.0, |m, x| x.abs().max(m)))
}

/// A chain is put on to hear what it does, and louder is always thought better.
#[test]
fn a_ready_made_chain_leaves_the_level_about_where_it_was() {
    let mut off = Vec::new();
    for (of, all) in MADE {
        let mut s = Session::new(Config::default());
        let sound = sound(of);
        s.adopt_take(1, vec![sound.clone(), sound]);
        s.edit_all([
            Command::from(TrackCommand::Add { id: T, kind: TrackKind::Audio, name: "a".into() }),
            ClipCommand::AddAudio {
                track: T,
                clip: ClipId(100),
                source: AudioSource::Take(1),
                start: MusicalTime::ZERO,
                len: END,
                offset_samples: 0,
            }
            .into(),
        ]);
        let bounce = |s: &mut Session| {
            let (l, r) = s.bounce(MusicalTime::ZERO, END);
            level(&l, &r)
        };
        let (was, _) = bounce(&mut s);
        for made in *all {
            let mut ids = s.ids().clone();
            let chain = made.chain();
            let cmds = applause_edit::ops::plugins::put_chain(s.document(), &mut ids, T, 0, None, &chain);
            assert!(!s.edit_all(cmds).is_empty(), "{}", made.name);
            assert_eq!(s.document().track(T).unwrap().fx.len(), chain.len());
            let (is, peak) = bounce(&mut s);
            println!("{:28} {:+5.1} dB, peak {peak:.2}", made.name, is - was);
            // These two are for making it loud.
            let most = if ["Loud Master", "Speech"].contains(&made.name) { 9.0 } else { 4.0 };
            if (is - was).abs() > most || peak > 1.0 {
                off.push((made.name, is - was, peak));
            }
            for _ in 0..chain.len() {
                let (track, slot) = (T, PluginSlot::Fx(0));
                s.edit_all([Command::from(PluginCommand::Remove { track, slot })]);
            }
        }
    }
    assert!(off.is_empty(), "{off:?}");
}

fn window(presets: &std::path::Path) -> Harness<'static, App> {
    let mut a = App::demo(Shape::demo());
    a.presets = Some(applause_studio::presets::Library::new(presets));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    app::setup(&h.ctx);
    let track = h.state().session.document().tracks[0].id;
    h.state_mut().driver.edit.selection.select_track(track);
    h.run_steps(4);
    h
}

fn act(h: &mut Harness<'static, App>, id: &'static str) {
    h.state_mut().dispatch(vec![Intent::act(id)]);
    h.run_steps(4);
}

fn typed(h: &mut Harness<'static, App>, text: &str) {
    h.event(egui::Event::Text(text.into()));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(4);
}

fn on_first(h: &Harness<'static, App>) -> Vec<String> {
    let fx = &h.state().session.document().tracks[0].fx;
    fx.iter().map(|p| format!("{:?}", p.plugin)).collect()
}

#[test]
fn a_chain_is_chosen_kept_used_again_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("presets");
    let mut h = window(&root);
    let was = on_first(&h);
    act(&mut h, "view.insert-chain");
    typed(&mut h, "lead voc");
    let with = on_first(&h);
    let chain = made("Lead Vocal").unwrap().chain();
    let added: Vec<String> = chain.iter().map(|p| format!("{:?}", p.plugin)).collect();
    assert_eq!(with, [was.clone(), added].concat(), "after what was there");
    act(&mut h, "edit.undo");
    assert_eq!(on_first(&h), was, "one step");
    act(&mut h, "edit.redo");

    // Found among the effects too.
    act(&mut h, "view.insert-plugin");
    h.event(egui::Event::Text("lead voc".into()));
    h.run_steps(3);
    assert!(h.query_by_label("Lead Vocal").is_some());
    h.key_press(Key::Escape);
    h.run_steps(3);

    act(&mut h, "view.keep-chain");
    typed(&mut h, "My Voice");
    assert_eq!(Library::beside(&root).names(), ["My Voice"], "{}", h.state().status);
    act(&mut h, "view.insert-chain");
    typed(&mut h, "my voice");
    assert_eq!(on_first(&h), [with.clone(), with].concat());

    act(&mut h, "view.insert-chain");
    h.get_by_label("Delete").click();
    h.run_steps(4);
    assert!(Library::beside(&root).names().is_empty());
    assert!(h.query_by_label("My Voice").is_none());
}
