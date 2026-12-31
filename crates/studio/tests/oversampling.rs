//! **Running a plugin faster**, chosen in its window and in the menu of its slot.

use applause_studio_shared as _;

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, Oversampling, PluginCommand, PluginRef, PluginSlot};
use applause_studio::{app, App, Intent};
use egui::vec2;
use egui_kittest::{kittest::Queryable, Harness};

const ID: ProcessorId = ProcessorId(900);

fn window(id: BuiltinId) -> Harness<'static, App> {
    let mut app = App::new();
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Fx(0),
        id: ID,
        plugin: PluginRef::Builtin(id),
    });
    app.editors.push(ID);
    let builder = Harness::builder()
        .with_size(vec2(1000.0, 760.0))
        .with_pixels_per_point(2.0);
    let mut h = builder.build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    app::setup(&h.ctx);
    h.run_steps(4);
    h
}

fn now(h: &Harness<'static, App>) -> Oversampling {
    h.state().session.document().tracks[0].fx[0].oversampling
}

fn press(h: &mut Harness<'static, App>, what: &str) {
    let at = h.get_by_label(what).rect().center() / h.ctx.pixels_per_point();
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
        h.run_steps(2);
    }
    if let Some(dir) = std::env::var_os("OVERSAMPLING_PICTURES") {
        let path = std::path::Path::new(&dir).join(format!("{}-{what}.png", now(h).times));
        h.render().unwrap().save(path).unwrap();
    }
}

#[test]
fn it_is_chosen_in_the_window_and_is_one_step() {
    let mut h = window(BuiltinId::Saturator);
    press(&mut h, "Oversampling");
    press(&mut h, "4×: fewer still");
    let (times, only_exporting) = (4, false);
    assert_eq!(
        now(&h),
        Oversampling {
            times,
            only_exporting
        }
    );
    press(&mut h, "Oversampling");
    press(&mut h, "Only When Exporting");
    assert!(now(&h).only_exporting);
    press(&mut h, "Oversampling");
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run_steps(3);
    assert!(!now(&h).only_exporting && now(&h).times == 4);
}

#[test]
fn an_effect_for_notes_has_none() {
    let arp = BuiltinId::Shaper(applause_model::plugin::ShaperId::Arpeggiator);
    assert!(window(arp).query_by_label("Oversampling").is_none());
}
