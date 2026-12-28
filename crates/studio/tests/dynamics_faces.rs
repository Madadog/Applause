//! **The windows of the limiter, the multiband compressor and the transient
//! shaper**: with a hand on the mouse, and what they look like with the mix
//! going through them.

mod rig;

use applause_studio_shared as _;

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_session::effects::limiter::Limiter as L;
use applause_session::effects::multiband::{param, Field, Multiband as M};
use applause_session::effects::transient::Transient as T;
use applause_session::shelf;
use applause_studio::theme::Theme;
use applause_studio::{app, App, Intent};
use egui::{vec2, PointerButton, Pos2, Vec2};
use egui_kittest::{kittest::Queryable, Harness};
use rig::{Rig, CHORDS, DRUMS};

const ID: ProcessorId = ProcessorId(900);

fn window(id: BuiltinId, sets: &[(u32, f32)]) -> Harness<'static, App> {
    let mut app = App::new();
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    let slot = PluginSlot::Fx(0);
    app.session.edit(PluginCommand::Insert {
        track,
        slot,
        id: ID,
        plugin: PluginRef::Builtin(id),
    });
    for &(param, value) in sets {
        app.session.edit(PluginCommand::SetParam {
            track,
            slot,
            param,
            value: value.into(),
        });
    }
    app.editors.push(ID);
    let builder = Harness::builder().with_size(vec2(1000.0, 760.0));
    let mut h = builder.build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    app::setup(&h.ctx);
    h.run_steps(4);
    h
}

fn instance(h: &Harness<'static, App>) -> PluginInstance {
    h.state().session.document().tracks[0].fx[0].clone()
}

fn value(h: &Harness<'static, App>, id: u32) -> Option<f32> {
    let i = instance(h);
    let set = i.params.iter().find(|(p, _)| *p == id);
    set.map(|(_, v)| *v as f32)
}

fn undo(h: &mut Harness<'static, App>) {
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run_steps(3);
}

fn button(h: &mut Harness<'static, App>, at: Pos2, pressed: bool) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    });
    h.run_steps(2);
}

/// Take what is called `name` and carry it by `by`, in three steps.
fn carry(h: &mut Harness<'static, App>, name: &str, by: Vec2) {
    let from = h.get_by_label(name).rect().center();
    h.event(egui::Event::PointerMoved(from));
    h.run_steps(1);
    button(h, from, true);
    for k in 1..=3 {
        h.event(egui::Event::PointerMoved(from + by * k as f32 / 3.0));
        h.run_steps(2);
    }
    button(h, from + by, false);
}

/// Carry `name` by `by`: what `id` is then, having checked that it is one thing
/// to undo.
fn carried(id: BuiltinId, sets: &[(u32, f32)], name: &str, by: Vec2, param: u32) -> f32 {
    let mut h = window(id, sets);
    let before = value(&h, param);
    carry(&mut h, name, by);
    let after = value(&h, param);
    assert_ne!(after, before, "{name} did nothing");
    undo(&mut h);
    assert_eq!(value(&h, param), before, "{name} is not one step");
    after.unwrap()
}

#[test]
fn the_lines_of_the_limiter_are_its_gain_and_its_ceiling() {
    let up_down = |name, by, param| carried(BuiltinId::Limiter, &[], name, vec2(0.0, by), param);
    let gain = up_down("gain line", 40.0, L::GAIN);
    // Down is more, by as much as the scale says.
    assert!((5.0..9.0).contains(&gain), "{gain}");
    let ceiling = up_down("ceiling line", 30.0, L::CEILING);
    assert!((-8.0..-4.0).contains(&ceiling), "{ceiling}");
}

#[test]
fn every_band_has_its_lines_and_the_crossovers_go_sideways() {
    let id = BuiltinId::Multiband;
    let four = [(M::BANDS, 1.0)];
    for band in 0..4 {
        let down = param(band, Field::DownFrom);
        let name = format!("band {} down above", band + 1);
        let v = carried(id, &four, &name, vec2(0.0, -20.0), down);
        assert!((-20.0..-12.0).contains(&v), "{name}: {v}");
        let up = param(band, Field::UpFrom);
        let name = format!("band {} up below", band + 1);
        let v = carried(id, &four, &name, vec2(0.0, 20.0), up);
        assert!((-55.0..-45.0).contains(&v), "{name}: {v}");
    }
    let hz = carried(
        id,
        &four,
        "crossover 2 handle",
        vec2(-40.0, 0.0),
        M::CROSS[1],
    );
    assert!((800.0..2_300.0).contains(&hz), "{hz}");
    // One can be carried past another, and is kept from it.
    let hz = carried(
        id,
        &four,
        "crossover 1 handle",
        vec2(300.0, 0.0),
        M::CROSS[0],
    );
    assert!(hz > 2_500.0, "{hz}");
    let v = carried(
        id,
        &[],
        "down ratio handle",
        vec2(0.0, 25.0),
        param(0, Field::DownRatio),
    );
    assert!(v > 3.0, "{v}");
    let v = carried(
        id,
        &[],
        "up ratio handle",
        vec2(0.0, -20.0),
        param(0, Field::UpRatio),
    );
    assert!(v > 1.3, "{v}");
}

#[test]
fn a_band_is_picked_by_its_picture_and_its_knobs_are_the_ones_shown() {
    let mut h = window(BuiltinId::Multiband, &[]);
    h.get_by_label("1 attack ms");
    let at = h.get_by_label("band 3").rect();
    let at = at.min + vec2(at.width() * 0.5, 40.0);
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    button(&mut h, at, true);
    button(&mut h, at, false);
    assert!(h.query_by_label("1 attack ms").is_none());
    h.get_by_label("3 attack ms");
    h.get_by_label("band 3 mute").click();
    h.run_steps(3);
    assert_eq!(value(&h, param(2, Field::Muted)), Some(1.0));
}

#[test]
fn the_beginning_and_the_tail_of_the_hit_are_dragged() {
    let id = BuiltinId::Transient;
    for (sets, name, param) in [
        (&[][..], "attack handle", T::ATTACK),
        (&[], "sustain handle", T::SUSTAIN),
        (&[(T::WORKS_ON, 1.0)], "low sustain handle", T::SUSTAIN),
        (&[(T::WORKS_ON, 1.0)], "high attack handle", T::HIGH_ATTACK),
    ] {
        let up = carried(id, sets, name, vec2(0.0, -20.0), param);
        assert!((4.0..24.1).contains(&up), "{name}: {up}");
        let down = carried(id, sets, name, vec2(0.0, 20.0), param);
        assert!((-24.1..-4.0).contains(&down), "{name}: {down}");
    }
}

#[test]
fn the_clip_of_the_transient_shaper_is_made_clean_beside_it() {
    let mut h = window(BuiltinId::Transient, &[(T::CLIP, 1.0)]);
    let clip = h.get_by_label("clips").rect();
    let clean = h.get_by_label("oversampling");
    assert!(clean.rect().top() >= clip.bottom() && clean.rect().left() == clip.left());
    clean.click();
    h.run_steps(3);
    assert_eq!(value(&h, T::CLEAN), Some(1.0));
    assert_eq!(value(&h, T::CLIP), Some(1.0));
    undo(&mut h);
    assert_eq!(value(&h, T::CLEAN).unwrap_or(0.0), 0.0);
}

/// What it is called, what is shown, on which track of the mix, how it is set,
/// and in which theme.
type Picture<'a> = (&'a str, BuiltinId, TrackId, &'a [(u32, f32)], Theme);

/// What a preset of `id` sets.
fn preset(id: BuiltinId, name: &str) -> Vec<(u32, f32)> {
    let found = shelf::presets(id).iter().find(|p| p.name == name);
    found.unwrap_or_else(|| panic!("no {name}")).sets.clone()
}

#[test]
fn the_faces_with_the_mix_going_through_them() {
    let mut seen = egui_kittest::SnapshotResults::new();
    let split = [
        preset(BuiltinId::Transient, "Kick with less boom"),
        vec![(T::HIGH_ATTACK, 8.0)],
    ]
    .concat();
    let over = preset(BuiltinId::Multiband, "Over the top");
    let loud = preset(BuiltinId::Limiter, "As loud as it goes");
    let snap = preset(BuiltinId::Transient, "Let the room in");
    let four = preset(BuiltinId::Multiband, "Dense master");
    let clean = [(L::GAIN, 8.0)];
    let all: [Picture<'_>; 7] = [
        ("limiter", BuiltinId::Limiter, DRUMS, &clean, Theme::Dark),
        ("multiband", BuiltinId::Multiband, DRUMS, &over, Theme::Dark),
        (
            "transient",
            BuiltinId::Transient,
            DRUMS,
            &split,
            Theme::Dark,
        ),
        (
            "multiband",
            BuiltinId::Multiband,
            CHORDS,
            &four,
            Theme::Light,
        ),
        ("limiter", BuiltinId::Limiter, DRUMS, &loud, Theme::Light),
        (
            "transient",
            BuiltinId::Transient,
            DRUMS,
            &snap,
            Theme::Light,
        ),
        (
            "multiband",
            BuiltinId::Multiband,
            DRUMS,
            &four,
            Theme::Midnight,
        ),
    ];
    // Four of them are kept; `ALL_PICTURES=1` with `UPDATE_SNAPSHOTS=1` takes
    // the others too.
    let every = std::env::var("ALL_PICTURES").is_ok();
    for (name, id, track, sets, theme) in &all[..if every { all.len() } else { 4 }] {
        let mut rig = Rig::new(*track, *id, sets, *theme);
        if *name == "multiband" {
            let id = rig.processor;
            rig.h.state_mut().faces.state(id).multiband.band = 1;
        }
        rig.play(6.3);
        rig.picture();
        let theme = theme.name().to_lowercase();
        seen.add(rig.h.try_snapshot(format!("face-{name}-{theme}")));
    }
}
