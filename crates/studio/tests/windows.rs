//! **The frame around a plugin's controls**: its meters, its switches and, for
//! an instrument, its keyboard.

use applause_studio_shared as _;

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::BuiltinId;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_session::{Config, Player};
use applause_studio::meter::FLOOR_DB;
use applause_studio::theme::Theme;
use applause_studio::App;
use egui::{vec2, Rect};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

const KEYS: TrackId = TrackId(1);
const SYNTH: ProcessorId = ProcessorId(101);
const CUT: ProcessorId = ProcessorId(102);

fn insert(slot: PluginSlot, id: ProcessorId, plugin: BuiltinId) -> Command {
    PluginCommand::Insert {
        track: KEYS,
        slot,
        id,
        plugin: PluginRef::Builtin(plugin),
    }
    .into()
}

/// One track: a synth into 12 dB of cut, with both windows open if `open`.
fn app(open: &[ProcessorId], size: egui::Vec2) -> Harness<'static, App> {
    let mut app = App::new();
    app.mixer = false;
    app.settings.scale = 1.0;
    app.session.edit_all([
        TrackCommand::Add {
            id: KEYS,
            kind: TrackKind::Midi,
            name: "Keys".into(),
        }
        .into(),
        insert(PluginSlot::Instrument, SYNTH, BuiltinId::PolySynth),
        insert(PluginSlot::Fx(0), CUT, BuiltinId::Gain),
        PluginCommand::SetParam {
            track: KEYS,
            slot: PluginSlot::Fx(0),
            param: 0,
            value: -12.0,
        }
        .into(),
    ]);
    app.editors = open.to_vec();
    // The frame is what is looked at here: round sliders, not round a face,
    // which is as wide as what it shows.
    for id in [BuiltinId::Gain, BuiltinId::PolySynth] {
        app.settings.faces.show_sliders(id, true);
    }
    let mut h = Harness::builder()
        .with_size(size)
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run_steps(3);
    h
}

fn play(h: &mut Harness<'static, App>, player: &mut Player, frames: usize) {
    for _ in 0..frames {
        player.play(&mut [0.0f32; 1600], 2, 48_000.0);
        h.step();
    }
}

fn device(h: &mut Harness<'static, App>) -> Player {
    let session = &mut h.state_mut().session;
    let cfg = Config::default();
    session.open_device_by_hand(cfg).0
}

#[test]
fn an_effects_window_shows_what_goes_in_against_what_comes_out() {
    let mut h = app(&[SYNTH, CUT], vec2(900.0, 600.0));
    let mut player = device(&mut h);
    play(&mut h, &mut player, 2);
    h.state_mut()
        .session
        .audition(Some(applause_session::Audition {
            track: KEYS,
            pitch: 57,
            velocity: 0.9,
        }));
    play(&mut h, &mut player, 6);
    let app = h.state();
    let (synth, cut) = (app.gauges.of(SYNTH), app.gauges.of(CUT));
    assert_eq!((synth.len(), cut.len()), (1, 2), "a synth makes its sound");
    let of = |b: &applause_studio::meter::Ballistics| b.columns[0].rms;
    assert!(of(&synth[0]) > -50.0, "{}", of(&synth[0]));
    assert!((of(&synth[0]) - of(&cut[0])).abs() < 0.1, "the same point");
    assert!((of(&cut[0]) - of(&cut[1]) - 12.0).abs() < 0.2);
    assert!(app.wants_frames(), "they are on the move");
    // Both windows ask, and the point they share once.
    assert_eq!(app.session.probing().len(), 2);

    // Only what is open is listened to.
    h.state_mut().editors.clear();
    play(&mut h, &mut player, 2);
    assert!(h.state().session.probing().is_empty());
    assert!(h.state().gauges.of(CUT).is_empty());
}

#[test]
fn a_meter_falls_back_when_the_sound_goes_and_leaves_its_maximum() {
    let mut h = app(&[SYNTH], vec2(900.0, 600.0));
    let mut player = device(&mut h);
    h.state_mut()
        .session
        .audition(Some(applause_session::Audition {
            track: KEYS,
            pitch: 57,
            velocity: 0.9,
        }));
    play(&mut h, &mut player, 6);
    // The device goes while it sounds. What was the last average is not.
    drop(player);
    h.run_steps(40);
    let b = h.state().gauges.of(SYNTH)[0];
    assert!(!b.moving() && b.columns[0].rms <= FLOOR_DB);
    assert!(b.max > 0.0);
    assert!(!h.state().wants_frames());
    h.get_by_label_contains("Level out").click();
    h.run_steps(2);
    assert_eq!(h.state().gauges.of(SYNTH)[0].max, 0.0);
}

#[test]
fn the_switches_and_the_meters_fit_the_narrowest_window_there_is() {
    let names = ["Level in", "bypass", "presets", "remove"];
    for theme in Theme::ALL {
        let mut h = app(&[CUT], vec2(900.0, 600.0));
        let home = tempfile::tempdir().unwrap();
        h.state_mut().presets = Some(applause_studio::presets::Library::new(home.path()));
        h.state_mut().settings.theme = theme;
        h.run();
        let rects: Vec<(&str, Rect)> = names
            .iter()
            .map(|n| (*n, h.get_by_label_contains(n).rect()))
            .collect();
        for (i, (a, ra)) in rects.iter().enumerate() {
            for (b, rb) in &rects[i + 1..] {
                let lap = ra.intersect(*rb);
                assert!(
                    lap.width() <= 0.5 || lap.height() <= 0.5,
                    "{a} over {b}: {ra} {rb}"
                );
            }
        }
        let left = rects.iter().map(|(_, r)| r.min.x).fold(f32::MAX, f32::min);
        let right = rects.iter().map(|(_, r)| r.max.x).fold(0.0, f32::max);
        assert!(right - left <= 262.0, "{theme:?}: {left} to {right}");
    }
}

#[test]
fn the_view_buttons_never_run_into_the_readouts() {
    for width in [900.0, 960.0, 1000.0, 1100.0, 1280.0] {
        let h = app(&[], vec2(width, 600.0));
        let load = h.get_by_label("  0%").rect();
        let shown = [
            "Score",
            "Mixer",
            "Looper",
            "Visualiser",
            "Browser",
            "Routing",
        ];
        let last = shown
            .iter()
            .flat_map(|n| h.query_all_by_label(n))
            .map(|b| b.rect())
            .filter(|r| (r.center().y - load.center().y).abs() < 10.0)
            .fold(0.0, |x: f32, r| x.max(r.max.x));
        assert!(
            last > 0.0 && last <= load.min.x,
            "{width}: {last} over {load}"
        );
    }
}

#[test]
fn bypassing_is_one_step_back() {
    let mut h = app(&[CUT], vec2(900.0, 600.0));
    let bypassed = |h: &Harness<'static, App>| h.state().session.document().tracks[0].fx[0].bypass;
    h.get_by_label("bypass").click();
    h.run();
    assert!(bypassed(&h));
    h.state_mut().session.undo();
    h.run();
    assert!(!bypassed(&h));
}

fn press(h: &mut Harness<'static, App>, pos: egui::Pos2, pressed: bool) {
    h.hover_at(pos);
    h.input_mut().events.push(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
}

#[test]
fn the_keyboard_lights_what_is_played_and_plays_what_is_pressed() {
    let mut h = app(&[SYNTH, CUT], vec2(1280.0, 900.0));
    let mut player = device(&mut h);
    play(&mut h, &mut player, 1);
    // One: an effect is not played.
    let keys = h.get_by_label("Keyboard").rect();
    assert_eq!(h.state().session.auditioning(), None);

    // A press low on a key, then a slide along the others, then off them.
    let at = |part: f32, deep: f32| keys.lerp_inside(vec2(part, deep));
    press(&mut h, at(0.5, 0.95), true);
    let first = h.state().session.auditioning().expect("it sounds");
    assert!(first.track == KEYS && first.velocity > 0.9);
    play(&mut h, &mut player, 2);
    assert_eq!(h.state().boards.lit(SYNTH), [first.pitch]);
    assert!(h
        .get_by_label_contains("Keyboard, playing")
        .rect()
        .contains(at(0.5, 0.95)));
    h.hover_at(at(0.8, 0.95));
    h.step();
    let second = h.state().session.auditioning().unwrap();
    assert!(second.pitch > first.pitch + 8);
    h.hover_at(at(0.8, 0.95) + vec2(0.0, 80.0));
    h.step();
    assert_eq!(h.state().session.auditioning(), None);
    press(&mut h, at(0.8, 0.95) + vec2(0.0, 80.0), false);
    play(&mut h, &mut player, 8);
    assert!(h.state().boards.lit(SYNTH).is_empty());

    // A light touch is a quiet one.
    press(&mut h, at(0.5, 0.65), true);
    let soft = h.state().session.auditioning().unwrap();
    assert!(soft.velocity < first.velocity - 0.1);
    press(&mut h, at(0.5, 0.65), false);
    assert_eq!(h.state().session.auditioning(), None);
}

#[test]
fn a_key_that_is_held_asks_for_no_frames_and_one_going_dark_does() {
    let mut h = app(&[SYNTH], vec2(900.0, 600.0));
    let mut player = device(&mut h);
    h.state_mut().freeze_meters = true;
    let held = applause_session::Audition {
        track: KEYS,
        pitch: 60,
        velocity: 0.9,
    };
    h.state_mut().session.audition(Some(held));
    // The app lets go of what nothing on screen is holding, so straight from
    // the audio thread.
    player.play(&mut [0.0f32; 1600], 2, 48_000.0);
    h.step();
    assert!(h.state().boards.lit(SYNTH).contains(&60));
    player.play(&mut [0.0f32; 1600], 2, 48_000.0);
    h.step();
    assert!(h.state().wants_frames(), "it is going dark");
    h.run_steps(4);
    assert!(h.state().boards.lit(SYNTH).is_empty());
    assert!(!h.state().wants_frames());
}

#[test]
fn nothing_is_watched_with_no_instrument_open_or_with_the_keyboard_turned_off() {
    let mut h = app(&[CUT], vec2(900.0, 600.0));
    assert!(!h.state().session.watches_notes(SYNTH));
    h.state_mut().editors.push(SYNTH);
    h.step();
    assert!(h.state().session.watches_notes(SYNTH));
    h.state_mut().settings.window_keys = false;
    h.step();
    assert!(!h.state().session.watches_notes(SYNTH));
    assert!(h.query_by_label("Keyboard").is_none());
}

#[test]
fn a_track_of_drums_has_pads_with_their_names() {
    let mut h = app(&[], vec2(1200.0, 900.0));
    let app = h.state_mut();
    app.session.edit_all([
        PluginCommand::Remove {
            track: KEYS,
            slot: PluginSlot::Instrument,
        }
        .into(),
        insert(
            PluginSlot::Instrument,
            ProcessorId(103),
            BuiltinId::DrumMachine,
        ),
    ]);
    app.editors.push(ProcessorId(103));
    h.run_steps(4);
    assert!(h.query_by_label("Keyboard").is_none());
    let pads = h.get_by_label("Pads").rect();
    // The first of the map at the bottom left.
    press(&mut h, pads.left_bottom() + vec2(8.0, -6.0), true);
    let struck = h.state().session.auditioning().expect("it sounds");
    let map = applause_edit::drums::map_of(&h.state().session.document().tracks[0]).unwrap();
    assert_eq!(struck.pitch, map.get().lanes[0].note);
}

#[test]
fn an_instruments_window_and_an_effects_as_they_look_in_use() {
    use applause_studio::meter::Ballistics;
    let home = tempfile::tempdir().unwrap();
    let level = |db: f32| {
        let mut b = Ballistics::default();
        let x = 10f32.powf(db / 20.0);
        let level = applause_session::Level {
            peak: [x, x * 0.7],
            rms: [x * 0.4, x * 0.3],
            channels: 2,
        };
        b.take(&level, false, 0.0, 0.0);
        b
    };
    let mut pictures = egui_kittest::SnapshotResults::new();
    for (theme, of) in [
        (Theme::Dark, "dark"),
        (Theme::Light, "light"),
        (Theme::Midnight, "midnight"),
    ] {
        for (processor, what, size) in [
            (SYNTH, "instrument", vec2(900.0, 710.0)),
            (CUT, "effect", vec2(460.0, 300.0)),
        ] {
            let mut h = app(&[processor], size);
            // The synth as it opens, with its face.
            let faces = &mut h.state_mut().settings.faces;
            faces.show_sliders(BuiltinId::PolySynth, false);
            let mut player = device(&mut h);
            let app = h.state_mut();
            app.presets = Some(applause_studio::presets::Library::new(home.path()));
            app.settings.theme = theme;
            app.freeze_meters = true;
            app.session.edit(TrackCommand::SetArm {
                id: KEYS,
                arm: true,
            });
            play(&mut h, &mut player, 1);
            // A chord, some of it harder than the rest.
            let app = h.state_mut();
            for (pitch, velocity) in [(48, 120), (55, 60), (63, 90), (70, 30)] {
                app.session.write_midi(applause_session::RawMidi {
                    frame: 0,
                    data: [0x90, pitch, velocity],
                    len: 3,
                });
            }
            player.play(&mut [0.0f32; 1600], 2, 48_000.0);
            h.run_steps(2);
            let shown = match processor == SYNTH {
                true => [level(-5.0), Ballistics::default()],
                false => [level(1.2), level(-10.8)],
            };
            h.state_mut().gauges.set(processor, shown);
            h.step();
            if processor == SYNTH {
                assert_eq!(h.state().boards.lit(SYNTH), [48, 55, 63, 70]);
            }
            h.snapshot(format!("window-{what}-{of}"));
            pictures.extend_harness(&mut h);
        }
    }
}
