//! **The electric piano's window and the organ's, with a hand on the mouse.**

use applause_studio_shared as _;

use applause_model::automation::AutomationTarget;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_model::TransientCommand;
use applause_session::keys::electric::params::{param as e, TABLE as PIANO};
use applause_session::keys::electric::pickup::Kind;
use applause_session::keys::organ::params::{param as o, TABLE as ORGAN};
use applause_session::keys::{electric, organ};
use applause_session::{shelf, Player};
use applause_studio::{App, Intent};
use egui::{pos2, vec2, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::{kittest::Queryable, Harness};

const ID: ProcessorId = ProcessorId(900);

fn window(id: BuiltinId) -> Harness<'static, App> {
    let mut app = App::new();
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: ID,
        plugin: PluginRef::Builtin(id),
    });
    app.editors.push(ID);
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run_steps(4);
    h
}

fn instance(h: &Harness<'static, App>) -> PluginInstance {
    let tracks = &h.state().session.document().tracks;
    tracks[0].instrument.clone().unwrap()
}

fn value(h: &Harness<'static, App>, id: u32) -> f32 {
    let i = instance(h);
    let table = match i.plugin {
        PluginRef::Builtin(BuiltinId::Organ) => &ORGAN,
        _ => &PIANO,
    };
    let set = i.params.iter().find(|(p, _)| *p == id);
    set.map_or_else(|| table.spec(id).unwrap().rest, |(_, v)| *v as f32)
}

fn set(h: &mut Harness<'static, App>, param: u32, value: f64) {
    let session = &mut h.state_mut().session;
    let track = session.document().tracks[0].id;
    session.edit(PluginCommand::SetParam {
        track,
        slot: PluginSlot::Instrument,
        param,
        value,
    });
    h.run_steps(3);
}

fn undo(h: &mut Harness<'static, App>) {
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run_steps(3);
}

fn button(h: &mut Harness<'static, App>, at: Pos2, pressed: bool, modifiers: Modifiers) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    });
    h.run_steps(2);
}

/// Take hold of what has that name, so far from its middle, and move it by so
/// much.
fn drag_from(h: &mut Harness<'static, App>, what: &str, off: Vec2, by: Vec2, with: Modifiers) {
    let at = h.get_by_label(what).rect().center() + off;
    h.event(egui::Event::PointerMoved(at));
    h.input_mut().modifiers = with;
    h.run_steps(1);
    button(h, at, true, with);
    for k in 1..=6 {
        h.event(egui::Event::PointerMoved(at + by * (k as f32 / 6.0)));
        h.run_steps(1);
    }
    button(h, at + by, false, with);
    h.input_mut().modifiers = Modifiers::NONE;
    h.run_steps(1);
}

fn drag(h: &mut Harness<'static, App>, what: &str, by: Vec2) {
    drag_from(h, what, Vec2::ZERO, by, Modifiers::NONE);
}

#[test]
fn a_tines_pickup_is_moved_nearer_and_to_the_side_in_one() {
    let mut h = window(BuiltinId::ElectricPiano);
    let before = [e::DISTANCE, e::POSITION].map(|p| value(&h, p));
    let was = h.get_by_label("The pickup").rect().center();
    drag(&mut h, "The pickup", vec2(-14.0, 12.0));
    let after = [e::DISTANCE, e::POSITION].map(|p| value(&h, p));
    let moved = h.get_by_label("The pickup").rect().center() - was;
    // A millimetre is 21 points, whichever way it is.
    assert!(
        (moved.x / 21.0 - (after[0] - before[0])).abs() < 0.02,
        "{after:?}"
    );
    assert!(
        (moved.y / 21.0 - 0.016 * (after[1] - before[1])).abs() < 0.02,
        "{after:?}"
    );
    assert!(moved.x < -7.0 && moved.y > 6.0, "{moved}");
    undo(&mut h);
    let again = [e::DISTANCE, e::POSITION].map(|p| value(&h, p));
    assert_eq!(again, before);
}

#[test]
fn a_reeds_slot_is_made_wider_and_the_reed_put_in_the_middle_of_it() {
    let mut h = window(BuiltinId::ElectricPiano);
    assert!(h.query_by_label("The edge of the slot").is_none());
    set(&mut h, e::KIND, Kind::Reed as u8 as f64);
    let (near, aside) = (value(&h, e::DISTANCE), value(&h, e::POSITION));
    drag(&mut h, "The edge of the slot", vec2(0.0, -14.0));
    assert!(value(&h, e::DISTANCE) > near + 0.5);
    assert_eq!(value(&h, e::POSITION), aside);
    drag(&mut h, "The pickup", vec2(0.0, -60.0));
    assert_eq!(value(&h, e::POSITION), 0.0);
    undo(&mut h);
    assert_eq!(value(&h, e::POSITION), aside);
}

#[test]
fn a_strings_pickup_goes_along_it_and_the_hammer_has_nowhere_to_go() {
    let mut h = window(BuiltinId::ElectricPiano);
    assert!(h.query_by_label("The hammer").is_some());
    set(&mut h, e::KIND, Kind::String as u8 as f64);
    assert!(h.query_by_label("The hammer").is_none());
    let before = value(&h, e::POSITION);
    drag(&mut h, "The pickup", vec2(40.0, 0.0));
    assert!(value(&h, e::POSITION) > before + 15.0);
    drag(&mut h, "The pickup", vec2(0.0, 300.0));
    assert_eq!(value(&h, e::DISTANCE), 0.4);
}

#[test]
fn the_hammer_is_put_where_it_strikes_and_made_harder() {
    let mut h = window(BuiltinId::ElectricPiano);
    let before = [e::STRIKE, e::HARDNESS].map(|p| value(&h, p));
    drag(&mut h, "The hammer", vec2(30.0, -6.0));
    let after = [e::STRIKE, e::HARDNESS].map(|p| value(&h, p));
    assert!(after[0] > before[0] + 10.0 && after[1] > before[1] + 10.0);
    undo(&mut h);
    assert_eq!([e::STRIKE, e::HARDNESS].map(|p| value(&h, p)), before);
}

#[test]
fn a_key_in_the_row_of_them_is_played() {
    let mut h = window(BuiltinId::ElectricPiano);
    let row = h.get_by_label("Every key").rect();
    let at = pos2(
        row.min.x + (60.5 - 21.0) / 88.0 * row.width(),
        row.center().y,
    );
    h.event(egui::Event::PointerMoved(at));
    button(&mut h, at, true, Modifiers::NONE);
    let sounding = |h: &Harness<'static, App>| h.state().session.auditioning().map(|a| a.pitch);
    assert_eq!(sounding(&h), Some(60));
    button(&mut h, at, false, Modifiers::NONE);
    h.run_steps(2);
    assert_eq!(sounding(&h), None);
}

#[test]
fn the_preamp_is_leaned_by_its_picture() {
    let mut h = window(BuiltinId::ElectricPiano);
    h.get_by_label("Through page").click();
    h.run_steps(3);
    drag(&mut h, "The preamp's bass", vec2(0.0, -20.0));
    assert!(value(&h, e::BASS) > 3.0, "{}", value(&h, e::BASS));
    assert_eq!(value(&h, e::TREBLE), 0.0);
}

#[test]
fn a_drawbar_is_pulled_out_a_step_at_a_time_and_with_shift_between_them() {
    let mut h = window(BuiltinId::Organ);
    let bar = o::UPPER + 3;
    assert_eq!(value(&h, bar), 0.0);
    drag(&mut h, "upper 4'", vec2(0.0, 13.5 * 5.0 + 3.0));
    assert_eq!(value(&h, bar), 5.0);
    undo(&mut h);
    assert_eq!(value(&h, bar), 0.0, "it took more than one to undo");
    let by = vec2(0.0, 13.5 * 2.5);
    drag_from(&mut h, "upper 4'", Vec2::ZERO, by, Modifiers::SHIFT);
    assert!((value(&h, bar) - 2.5).abs() < 0.3, "{}", value(&h, bar));
    // Past either end it stays there.
    drag(&mut h, "upper 4'", vec2(0.0, -200.0));
    assert_eq!(value(&h, bar), 0.0);
}

#[test]
fn a_drawbar_goes_to_where_it_is_pressed() {
    let mut h = window(BuiltinId::Organ);
    let rect = h.get_by_label("lower 2'").rect();
    // The bars come out sixteen under the top of what is pressed.
    let at = pos2(rect.center().x, rect.min.y + 16.0 + 13.5 + 13.5 * 6.0);
    h.event(egui::Event::PointerMoved(at));
    button(&mut h, at, true, Modifiers::NONE);
    button(&mut h, at, false, Modifiers::NONE);
    assert_eq!(value(&h, o::LOWER + 5), 6.0);
}

#[test]
fn a_controllers_fader_can_learn_a_drawbar() {
    let mut h = window(BuiltinId::Organ);
    h.get_by_label("upper 2'").click_secondary();
    h.run_steps(3);
    h.get_by_label("Learn MIDI CC").click();
    h.run_steps(3);
    let armed = h.state().driver.learn.armed.expect("it learns nothing");
    let param = o::UPPER + 5;
    assert_eq!(
        armed.target,
        AutomationTarget::PluginParam {
            processor: ID,
            param
        }
    );
    assert_eq!((armed.min, armed.max), (0.0, 8.0));
}

fn upper(h: &Harness<'static, App>) -> String {
    let mut bars = [0.0; 9];
    for (k, bar) in bars.iter_mut().enumerate() {
        *bar = value(h, o::UPPER + k as u32);
    }
    organ::registration::write(&bars)
}

fn types(h: &mut Harness<'static, App>, text: &str) {
    h.get_by_label("Upper drawbars").click();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, egui::Key::A);
    h.run_steps(1);
    h.get_by_label("Upper drawbars").type_text(text);
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
}

#[test]
fn a_registration_is_typed_and_is_one_thing_to_undo() {
    let mut h = window(BuiltinId::Organ);
    assert_eq!(upper(&h), "88 8000 000");
    types(&mut h, "80 8808 008");
    assert_eq!(upper(&h), "80 8808 008");
    undo(&mut h);
    assert_eq!(upper(&h), "88 8000 000");
    // One that is not one changes nothing.
    types(&mut h, "88 9");
    assert_eq!(upper(&h), "88 8000 000");
}

#[test]
fn a_tablet_is_pressed_and_what_belongs_to_it_can_be_too() {
    let mut h = window(BuiltinId::Organ);
    h.get_by_label("percussion decay").click();
    h.run_steps(3);
    assert_eq!(value(&h, o::FAST), 1.0, "there is no percussion");
    h.get_by_label("percussion").click();
    h.run_steps(3);
    assert_eq!(value(&h, o::PERCUSSION), 1.0);
    h.get_by_label("percussion decay").click();
    h.run_steps(3);
    assert_eq!(value(&h, o::FAST), 0.0);
}

#[test]
fn either_microphone_moves_both() {
    let mut h = window(BuiltinId::Organ);
    let before = [o::ANGLE, o::DISTANCE].map(|p| value(&h, p));
    // Outwards and back: a wider angle, and further off.
    drag(&mut h, "The right microphone", vec2(20.0, -30.0));
    let after = [o::ANGLE, o::DISTANCE].map(|p| value(&h, p));
    assert!(
        after[0] > before[0] + 15.0 && after[1] > before[1],
        "{after:?}"
    );
    undo(&mut h);
    assert_eq!([o::ANGLE, o::DISTANCE].map(|p| value(&h, p)), before);
    drag(&mut h, "The left microphone", vec2(-20.0, -30.0));
    let left = [o::ANGLE, o::DISTANCE].map(|p| value(&h, p));
    assert!((left[0] - after[0]).abs() < 1.0, "{left:?} and {after:?}");
}

#[test]
fn every_parameter_of_both_is_on_one_of_their_pages() {
    for (id, table, pages) in [
        (
            BuiltinId::ElectricPiano,
            &PIANO,
            ["Piano page", "Through page"],
        ),
        (BuiltinId::Organ, &ORGAN, ["Organ page", "Rotary page"]),
    ] {
        let mut h = window(id);
        let mut missing: Vec<&str> = table.specs.iter().map(|s| s.name).collect();
        for page in pages {
            h.get_by_label(page).click();
            h.run_steps(3);
            missing.retain(|name| h.query_all_by_label_contains(name).next().is_none());
        }
        assert_eq!(missing, [""; 0], "{id:?}");
    }
}

#[test]
fn the_box_at_the_top_says_which_sound_it_is_and_whether_it_was_changed() {
    for (id, turned) in [
        (BuiltinId::ElectricPiano, e::DECAY),
        (BuiltinId::Organ, o::CLICK),
    ] {
        let mut h = window(id);
        let shows = |h: &Harness<'static, App>, text: &str| {
            let found = h.get_by_label("Which instrument");
            assert_eq!(found.value().as_deref(), Some(text), "{id:?}");
        };
        for preset in &shelf::presets(id)[1..3] {
            h.get_by_label("Next instrument").click();
            h.run_steps(4);
            shows(&h, preset.name);
        }
        set(&mut h, turned, 0.7);
        shows(&h, &format!("{}, changed", shelf::presets(id)[2].name));
    }
}

/// A song with one of them playing the chords, its window open, a device and a
/// clock.
struct Played {
    ctx: egui::Context,
    app: App,
    player: Player,
    time: f64,
}

impl Played {
    fn new(id: BuiltinId) -> Self {
        let mut app = App::mix();
        // Somebody looks out for what is not drawn, as in the app itself.
        app.watched = true;
        app.mixer = false;
        app.session.edit(PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            id: ID,
            plugin: PluginRef::Builtin(id),
        });
        app.editors.push(ID);
        let ctx = egui::Context::default();
        applause_studio::app::setup(&ctx);
        let cfg = *app.session.config();
        let (player, _) = app.session.open_device_by_hand(cfg);
        Played {
            ctx,
            app,
            player,
            time: 0.0,
        }
    }

    /// A sixtieth of a second of it, and whether it wants another at once.
    fn frame(&mut self) -> bool {
        let mut out = [0.0f32; 1600];
        self.player.play(&mut out, 2, 48_000.0);
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            time: Some(self.time),
            ..Default::default()
        };
        let app = &mut self.app;
        let out = self.ctx.run_ui(input, |ui| app.frame(ui));
        let wait = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        wait < std::time::Duration::from_millis(50)
    }

    /// How many frames until it wants no more.
    fn rests(&mut self) -> usize {
        (0..1_200).take_while(|_| self.frame()).count()
    }
}

#[test]
fn a_window_moves_while_it_sounds_and_is_at_rest_when_it_does_not() {
    for (id, sounds) in [
        (BuiltinId::ElectricPiano, electric::watch::SWING),
        (BuiltinId::Organ, organ::watch::SOUNDS),
    ] {
        let mut w = Played::new(id);
        (0..10).for_each(|_| _ = w.frame());
        assert!(w.rests() < 300, "{id:?} before anything was played");
        w.app.session.transport(TransientCommand::Play);
        let moved = (0..150).filter(|_| w.frame()).count();
        assert!(moved > 140, "{id:?}: {moved} of 150");
        let told = w.app.faces.live(ID).told.last().unwrap()[sounds];
        assert!(told > 0.0, "{id:?} makes no sound");
        w.app.session.transport(TransientCommand::Stop);
        let after = w.rests();
        println!("{id:?} is at rest {after} frames after the song stops");
        assert!(after < 1_000, "{id:?}: {after}");
        let told = w.app.faces.live(ID).told.last().unwrap()[sounds];
        assert_eq!(told, 0.0, "{id:?}");
    }
}
