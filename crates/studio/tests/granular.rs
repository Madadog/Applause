//! **The granular effect's face**: the grains where they are cut from, and the
//! box they are cut in, taken hold of.

mod rig;

use applause_studio_shared as _;

use applause_model::plugin::BuiltinId;
use applause_session::effects::granular::params::param as p;
use applause_studio::theme::Theme;
use egui::{pos2, vec2, Pos2};
use egui_kittest::kittest::Queryable;

use rig::{Rig, CHORDS, TUNE};

#[test]
fn the_grains_on_the_tape() {
    let mut seen = egui_kittest::SnapshotResults::new();
    let mut shoot = |name: &str, rig: &mut Rig| {
        rig.picture();
        seen.add(rig.h.try_snapshot(name));
    };
    let sets = [
        (p::POSITION, 0.7),
        (p::SPRAY, 0.6),
        (p::SIZE, 160.0),
        (p::DENSITY, 60.0),
        (p::SPREAD, 12.0),
        (p::SCALE, 3.0),
        (p::REVERSE, 0.3),
        (p::WIDTH, 0.8),
        (p::TO_POSITION, 0.3),
        (p::SMEAR, 0.3),
        (p::MIX, 0.7),
    ];
    let mut rig = Rig::new(CHORDS, BuiltinId::Granular, &sets, Theme::Dark);
    rig.play(3.4);
    shoot("granular-cloud-dark", &mut rig);

    let sets = [
        (p::SYNC, 1.0),
        (p::EVERY_SYNC, 1.0),
        (p::PITCH, 12.0),
        (p::SPREAD, 7.0),
        (p::SCALE, 4.0),
        (p::SPRAY, 0.2),
        (p::SIZE, 240.0),
        (p::MIX, 1.0),
    ];
    let mut rig = Rig::new(TUNE, BuiltinId::Granular, &sets, Theme::Light);
    rig.play(2.6);
    let (session, id) = (&mut rig.h.state_mut().session, rig.processor);
    let (track, slot) = applause_studio::inspector::site(session.document(), id).unwrap();
    session.edit_all([applause_model::plugin::PluginCommand::SetParam {
        track,
        slot,
        param: p::FREEZE,
        value: 1.0,
    }
    .into()]);
    rig.run(1.2);
    shoot("granular-held-light", &mut rig);
}

fn value(rig: &Rig, id: u32) -> f32 {
    let session = &rig.h.state().session;
    let plugin = session.document().processor(rig.processor).unwrap();
    let set = plugin.params.iter().find(|(p, _)| *p == id);
    let rest = || {
        let infos = applause_session::effects::granular::params::infos();
        infos.iter().find(|i| i.id == id).unwrap().default
    };
    set.map_or_else(rest, |(_, v)| *v as f32)
}

#[test]
fn the_box_goes_where_its_rings_are_dragged_and_is_one_thing_to_undo() {
    let mut rig = Rig::new(CHORDS, BuiltinId::Granular, &[], Theme::Dark);
    let ring = rig.h.get_by_label("position and pitch").rect().center();
    let tape = rig.h.get_by_label("The tape").rect();
    let button = |rig: &mut Rig, pos: Pos2, pressed: bool| {
        rig.h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
        rig.run(0.05);
    };
    rig.h.event(egui::Event::PointerMoved(ring));
    // The tip has come up, and got out of the way.
    rig.run(0.4);
    button(&mut rig, ring, true);
    let to = pos2(ring.x - 0.2 * tape.width(), tape.min.y + 20.0);
    for at in [ring + vec2(-8.0, -4.0), to, to] {
        rig.h.event(egui::Event::PointerMoved(at));
        rig.run(0.05);
    }
    button(&mut rig, to, false);
    let (was, now) = (0.25, value(&rig, p::POSITION));
    assert!(now > was + 0.05, "{now} s back");
    assert!(value(&rig, p::PITCH) > 12.0);
    let undo = vec![applause_studio::Intent::act("edit.undo")];
    rig.h.state_mut().dispatch(undo);
    rig.run(0.05);
    assert_eq!(
        (value(&rig, p::POSITION), value(&rig, p::PITCH)),
        (was, 0.0)
    );
}
