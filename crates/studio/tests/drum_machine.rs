//! **The drum machine, from the outside**: that every way of adding a track
//! offers one, that it arrives as one step, and that every knob it has can be
//! got at as a slider. Its own window is in `drums_face.rs`.

use applause_studio_shared as _;

use applause_dsp::drums::{param, Slot};
use applause_model::plugin::{BuiltinId, PluginRef};
use applause_model::track::TrackKind;
use applause_studio::inspector::param_id;
use applause_studio::{App, Intent};
use egui_kittest::{kittest::Queryable, Harness};

fn app(app: App) -> Harness<'static, App> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    h
}

/// An app with a drum track in it and the machine's sliders open.
fn editing() -> Harness<'static, App> {
    let mut h = app(App::new());
    h.state_mut().dispatch(vec![Intent::act("track.add-drums")]);
    h.run();
    let drums = h.state().session.document().tracks[0].instrument.as_ref();
    let processor = drums.expect("it came with its instrument").id;
    let faces = &mut h.state_mut().settings.faces;
    faces.show_sliders(BuiltinId::DrumMachine, true);
    h.state_mut().editors.push(processor);
    // Laid out once before it is placed.
    h.run_steps(4);
    h
}

fn knobs(h: &Harness<'static, App>) -> Vec<(u32, f64)> {
    let tracks = &h.state().session.document().tracks;
    let drums = tracks[0].instrument.as_ref().unwrap();
    drums.params.iter().map(|(id, v)| (*id, *v)).collect()
}

#[test]
fn the_add_track_button_offers_a_drum_track() {
    let mut h = app(App::new());
    h.get_by_label("+ Add track").click();
    h.run();
    h.get_by_label("Drum Track").click();
    h.run();
    let doc = h.state().session.document();
    assert_eq!(doc.tracks.len(), 1);
    let track = &doc.tracks[0];
    assert_eq!(
        (track.name.as_str(), track.kind),
        ("Drums", TrackKind::Midi)
    );
    // Not this computer's default instrument, which only fills an empty slot.
    let instrument = track.instrument.as_ref().expect("an instrument");
    assert_eq!(
        instrument.plugin,
        PluginRef::Builtin(BuiltinId::DrumMachine)
    );
    assert!(
        !h.state().session.params(instrument.id).is_empty(),
        "and it is loaded"
    );
    // One step to make, one to unmake.
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert!(h.state().session.document().tracks.is_empty());
}

#[test]
fn the_track_menu_has_it_beside_the_other_kinds() {
    use applause_studio::command_bar::MENUS;
    let mut registry = applause_edit::Registry::standard();
    applause_studio::verbs::install(&mut registry);
    let track = MENUS.iter().find(|m| m.label == "Track").unwrap();
    let rows = track.rows(registry.all());
    let adds: Vec<_> = rows[0].iter().map(|a| a.title).collect();
    assert_eq!(
        adds,
        [
            "Add MIDI Track",
            "Add Audio Track",
            "Add Drum Track",
            "Add Bus",
            "Add Tracks from a File…"
        ]
    );
}

#[test]
fn choosing_a_kit_sets_the_kit_and_nothing_else() {
    let mut h = editing();
    h.get_by_label("kit").click();
    h.run_steps(4);
    h.get_by_label("Simple Acoustic").click();
    h.run_steps(2);
    h.get_by_label("Jazz Brushes").click();
    h.run_steps(2);
    assert_eq!(knobs(&h), [(param::KIT, 18.0)]);
}

#[test]
fn a_section_button_brings_its_knobs_into_view() {
    let mut h = editing();
    let processor = h.state().editors[0];
    let decay = param_id(processor, param::of(Slot::Hands, param::SLOT_DECAY));
    // A row that is out of sight is not drawn, so it has no response to read.
    let x = |h: &Harness<'static, App>| h.ctx.read_response(decay).map(|row| row.rect.left());
    assert_eq!(x(&h), None, "off to the right to begin with");
    // The button, not the heading it leads to.
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Hand Drums")
        .click();
    h.run_steps(4);
    let now = x(&h).expect("in sight");
    assert!((0.0..1280.0).contains(&now), "now at {now}");
}
