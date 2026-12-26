//! **The chip synth's window, with a hand on the mouse.**

use applause_studio_shared as _;

use applause_model::clip::ClipCommand;
use applause_model::document::Command;
use applause_model::ids::{ClipId, NoteId, ProcessorId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_model::TransientCommand;
use applause_session::retro::chips::{worn, Chip, CHIPS};
use applause_session::retro::draw::{Drawing, Lane};
use applause_session::retro::params::{param as p, rest, wave as w};
use applause_session::retro::presets::{Sound, SOUNDS};
use applause_studio::faces::retro::Page;
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2, PointerButton, Pos2, Rect};
use egui_kittest::{kittest::Queryable, Harness};

const ID: ProcessorId = ProcessorId(900);

fn window(page: Page) -> Harness<'static, App> {
    let mut app = App::new();
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: ID,
        plugin: PluginRef::Builtin(BuiltinId::Retro),
    });
    app.editors.push(ID);
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run_steps(4);
    h.state_mut().faces.state(ID).retro.page = page;
    h.run_steps(4);
    h
}

fn synth(h: &Harness<'static, App>) -> PluginInstance {
    let tracks = &h.state().session.document().tracks;
    tracks[0].instrument.clone().unwrap()
}

fn value(h: &Harness<'static, App>, id: u32) -> f32 {
    let i = synth(h);
    let set = i.params.iter().find(|(p, _)| *p == id);
    set.map_or_else(|| rest(id), |(_, v)| *v as f32)
}

fn drawing(h: &Harness<'static, App>) -> Drawing {
    let state = synth(h).state;
    state
        .as_deref()
        .and_then(Drawing::from_bytes)
        .unwrap_or_default()
}

fn undo(h: &mut Harness<'static, App>) {
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run_steps(3);
}

fn press(h: &mut Harness<'static, App>, at: Pos2, button: PointerButton) {
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Default::default(),
        });
        h.run_steps(2);
    }
}

/// Press at the first, go through the rest, and let go.
fn stroke(h: &mut Harness<'static, App>, through: &[Pos2]) {
    h.event(egui::Event::PointerMoved(through[0]));
    h.run_steps(1);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    h.event(button(through[0], true));
    h.run_steps(1);
    for at in &through[1..] {
        h.event(egui::Event::PointerMoved(*at));
        h.run_steps(1);
    }
    h.event(button(through[through.len() - 1], false));
    h.run_steps(3);
}

fn pick(h: &mut Harness<'static, App>, list: &str, row: &str) {
    h.get_by_label(list).click();
    h.run_steps(4);
    h.get_by_label(row).scroll_to_me();
    h.run_steps(4);
    h.get_by_label(row).click();
    h.run_steps(4);
}

fn inside(r: Rect, x: f32, y: f32) -> Pos2 {
    pos2(r.min.x + x * r.width(), r.max.y - y * r.height())
}

#[test]
fn a_sound_is_one_click_and_one_undo() {
    let mut h = window(Page::Sound);
    pick(&mut h, "Which sound", "SID filter bass");
    let s = Sound::named("SID filter bass").unwrap();
    for (id, v) in s.params() {
        assert_eq!(value(&h, id), v, "parameter {id}");
    }
    assert_eq!(drawing(&h), s.drawing());
    // And the next one is a click away, with nothing left of the last.
    h.get_by_label("Next sound").click();
    h.run_steps(4);
    let at = SOUNDS.iter().position(|o| o.name == s.name).unwrap();
    let next = &SOUNDS[at + 1];
    assert_eq!(drawing(&h), next.drawing());
    assert_eq!(synth(&h).params.len(), next.params().len());
    undo(&mut h);
    assert_eq!(value(&h, p::CUTOFF), 220.0);
    undo(&mut h);
    assert_eq!((synth(&h).params, synth(&h).state), (vec![], None));
}

#[test]
fn another_chip_leaves_the_notes_and_the_envelope_alone() {
    let mut h = window(Page::Sound);
    pick(&mut h, "Which sound", "Paula wave sequence");
    let before = drawing(&h);
    pick(&mut h, "Which chip", "Game Boy · LR35902");
    let chip = Chip::named("Game Boy").unwrap();
    assert_eq!(worn(|id| value(&h, id)).map(|c| c.name), Some(chip.name));
    assert_eq!(value(&h, p::SUSTAIN), 50.0);
    let after = drawing(&h);
    assert_eq!(after.lanes, before.lanes);
    assert_eq!(after.waves.len(), before.waves.len());
    assert!(after
        .waves
        .iter()
        .all(|w| (w.steps.len(), w.bits) == (32, 4)));
    undo(&mut h);
    assert_eq!(drawing(&h), before);
    // Every one of them can be put on and is then what the list says.
    for c in CHIPS {
        pick(&mut h, "Which chip", &format!("{} · {}", c.name, c.of));
        assert_eq!(worn(|id| value(&h, id)).map(|c| c.name), Some(c.name));
    }
}

#[test]
fn a_wave_is_drawn_with_the_mouse_in_one_stroke() {
    let mut h = window(Page::Waves);
    let before = drawing(&h);
    let r = h.get_by_label("Draw the wave").rect();
    // From the bottom at the left to the top at the right, in three moves.
    let path: Vec<Pos2> = [0.01, 0.4, 0.7, 0.99]
        .iter()
        .map(|t| inside(r, *t, *t))
        .collect();
    stroke(&mut h, &path);
    let steps = &drawing(&h).waves[0].steps;
    assert_eq!((steps[0], steps[31]), (0, 15));
    assert!(steps.windows(2).all(|w| w[1] >= w[0]), "{steps:?}");
    assert_eq!(drawing(&h).waves[1..], before.waves[1..]);
    undo(&mut h);
    assert_eq!(drawing(&h), before, "the stroke was one thing to undo");
    assert_eq!(synth(&h).state, None);

    // A press alone moves the one step under it.
    stroke(&mut h, &[inside(r, 0.5 / 32.0, 0.99)]);
    let steps = &drawing(&h).waves[0].steps;
    assert_eq!(steps[0], 15);
    assert_eq!(steps[1..], before.waves[0].steps[1..]);
}

#[test]
fn a_tool_a_size_and_another_wave() {
    let mut h = window(Page::Waves);
    h.get_by_label("Square wave").click();
    h.run_steps(3);
    let wave = &drawing(&h).waves[0];
    assert_eq!((wave.steps[0], wave.steps[31]), (15, 0));
    pick(&mut h, "Wave size", "64 x 6: Disk System");
    let wave = &drawing(&h).waves[0];
    assert_eq!((wave.steps.len(), wave.bits), (64, 6));
    assert_eq!((wave.steps[0], wave.steps[63]), (63, 0));
    h.get_by_label("Add a wave").click();
    h.run_steps(3);
    assert_eq!(drawing(&h).waves.len(), 9);
    h.get_by_label("Backwards wave").click();
    h.run_steps(3);
    let d = drawing(&h);
    assert_eq!((d.waves[0].steps[0], d.waves[1].steps[0]), (63, 0));
    // The new one is what is played, when it is asked for.
    h.get_by_label("A plays this wave").click();
    h.run_steps(3);
    assert_eq!(value(&h, p::OSC_A + p::WAVE), f32::from(w::DRAWN));
    assert_eq!(value(&h, p::OSC_A + p::DRAWN), 2.0);
    undo(&mut h);
    assert_eq!(value(&h, p::OSC_A + p::WAVE), f32::from(w::PULSE));
}

#[test]
fn an_lfo_is_drawn_too() {
    let mut h = window(Page::Waves);
    let r = h.get_by_label("Draw LFO 2").rect();
    stroke(&mut h, &[inside(r, 0.01, 0.99), inside(r, 0.99, 0.99)]);
    let d = drawing(&h);
    assert!(d.shapes[1].iter().all(|p| *p == 64), "{:?}", d.shapes[1]);
    assert_eq!(d.shapes[0], Drawing::default().shapes[0]);
}

#[test]
fn a_sequence_is_begun_drawn_looped_and_cleared() {
    let mut h = window(Page::Sequences);
    h.get_by_label("Arpeggio sequence").click();
    h.run_steps(3);
    h.get_by_label("Minor sequence").click();
    h.run_steps(3);
    let d = drawing(&h);
    let s = d.lane(Lane::Arpeggio);
    assert_eq!((&s.steps[..], s.repeat), (&[0, 3, 7][..], Some(0)));
    // Up an octave at its last step: twelve is the top while nothing is more.
    let r = h.get_by_label("Draw the Arpeggio sequence").rect();
    stroke(&mut h, &[inside(r, 0.9, 0.97)]);
    assert_eq!(drawing(&h).lane(Lane::Arpeggio).steps, [0, 3, 12]);
    // The loop to the second step, and the release at the third.
    let r = h.get_by_label("Loop and release points").rect();
    press(&mut h, inside(r, 0.5, 0.5), PointerButton::Primary);
    press(&mut h, inside(r, 0.9, 0.5), PointerButton::Secondary);
    let d = drawing(&h);
    let s = d.lane(Lane::Arpeggio);
    assert_eq!((s.repeat, s.release), (Some(1), Some(2)));
    press(&mut h, inside(r, 0.5, 0.5), PointerButton::Primary);
    assert_eq!(drawing(&h).lane(Lane::Arpeggio).repeat, None);
    h.get_by_label("Clear the sequence").click();
    h.run_steps(3);
    assert_eq!(*drawing(&h).lane(Lane::Arpeggio), Default::default());
    // An empty one begins where it changes nothing.
    h.get_by_label("Volume sequence").click();
    h.run_steps(3);
    h.get_by_label("Begin the Volume sequence").click();
    h.run_steps(3);
    assert_eq!(drawing(&h).lane(Lane::Volume).steps, [64; 8]);
}

#[test]
fn the_noise_is_wired_by_its_bits() {
    let mut h = window(Page::Chip);
    assert_eq!(value(&h, p::NOISE_TAPS), 3.0);
    h.get_by_label("Tap 6").click();
    h.run_steps(3);
    h.get_by_label("Tap 1").click();
    h.run_steps(3);
    assert_eq!(value(&h, p::NOISE_TAPS), 65.0, "the 2A03's short mode");
    pick(&mut h, "Noise wiring", "SID 23-bit");
    assert_eq!(value(&h, p::NOISE_BITS), 23.0);
    assert_eq!(value(&h, p::NOISE), 2.0);
}

#[test]
fn a_knob_is_turned_and_the_sliders_are_still_there() {
    let mut h = window(Page::Sound);
    let at = h.get_by_label("Fade").rect().center();
    stroke(&mut h, &[at, at - vec2(0.0, 20.0), at - vec2(0.0, 40.0)]);
    let longer = value(&h, p::DECAY);
    assert!(longer > 1.0, "{longer}");
    undo(&mut h);
    assert_eq!(value(&h, p::DECAY), rest(p::DECAY));
    h.get_by_label("Sliders").click();
    h.run_steps(4);
    assert!(h.query_by_label("Draw the wave").is_none());
    assert!(h.query_by_label("To begin with").is_none());
    h.get_by_label("Sliders").click();
    h.run_steps(4);
    h.get_by_label("Waves page").click();
    h.run_steps(4);
    assert!(h.query_by_label("Draw the wave").is_some());
}

#[test]
fn every_page_has_one_of_each_control() {
    for page in [Page::Sound, Page::Waves, Page::Sequences, Page::Chip] {
        let h = window(page);
        // egui paints a complaint over two with one id.
        assert!(h.query_by_label_contains("use of widget ID").is_none());
        let window = h
            .ctx
            .memory(|m| m.area_rect(egui::Id::new(("inspector", ID.get()))));
        let r = window.unwrap();
        assert!(r.width() < 870.0 && r.height() < 640.0, "{page:?}: {r:?}");
    }
}

#[test]
fn a_saved_preset_keeps_the_drawing() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(Page::Sound);
    h.state_mut().presets = Some(applause_studio::presets::Library::new(dir.path()));
    pick(&mut h, "Which sound", "Disk System bell");
    let drawn = drawing(&h);
    let library = h.state().presets.clone().unwrap();
    let i = synth(&h);
    let patch = applause_model::plugin::Patch {
        params: i.params.clone(),
        state: i.state.clone(),
        ..Default::default()
    };
    library.save(&i.plugin, "Mine", &patch).unwrap();
    pick(&mut h, "Which sound", "NES lead 25%");
    let load = applause_studio::intent::Preset::Load(ID, "Mine".into());
    h.state_mut().dispatch(vec![Intent::Preset(load)]);
    h.run_steps(3);
    assert_eq!(drawing(&h), drawn);
    assert_eq!(synth(&h), i);
}

#[test]
fn a_copy_of_the_track_has_a_drawing_of_its_own() {
    let mut h = window(Page::Waves);
    h.get_by_label("Square wave").click();
    h.run_steps(3);
    h.state_mut()
        .dispatch(vec![Intent::act("track.duplicate-selected")]);
    h.run_steps(3);
    let copy = |h: &Harness<'static, App>| {
        let tracks = &h.state().session.document().tracks;
        assert_eq!(tracks.len(), 2);
        let mut i = tracks.iter().filter_map(|t| t.instrument.as_ref());
        i.find(|i| i.id != ID).cloned().unwrap()
    };
    let before = copy(&h);
    assert_eq!(before.state, synth(&h).state);
    assert!(before.state.is_some());
    h.get_by_label("Upside down wave").click();
    h.run_steps(3);
    assert_ne!(synth(&h).state, before.state);
    assert_eq!(copy(&h), before);
}

#[test]
fn the_step_that_is_sounding_is_lit_and_the_window_rests_after_it() {
    let mut h = window(Page::Sequences);
    let cfg = *h.state().session.config();
    let (mut player, _) = h.state_mut().session.open_device_by_hand(cfg);
    let track = h.state().session.document().tracks[0].id;
    let mut run = |h: &mut Harness<'static, App>, frames: usize| {
        let mut steps = Vec::new();
        let mut out = vec![0.0f32; 1600];
        for _ in 0..frames {
            player.play(&mut out, 2, 48_000.0);
            h.step();
            let told = h.state_mut().faces.live(ID).told.last();
            steps.extend(told.map(|t| t[Lane::Volume as usize] as i32));
        }
        steps
    };
    // Eleven steps of volume, the last of them for when the key comes up.
    pick(&mut h, "Which sound", "NES snare");
    run(&mut h, 4);
    let beat = MusicalTime::BEAT;
    let (clip, pitch, start) = (ClipId(1), 60, MusicalTime::ZERO);
    h.state_mut().session.edit_all([
        Command::from(ClipCommand::AddMidi {
            track,
            clip,
            start,
            len: beat * 4,
        }),
        NoteCommand::Add {
            track,
            clip,
            note: NoteId(1),
            pitch,
            start,
            len: beat,
            velocity: 0.9,
        }
        .into(),
    ]);
    let transport = |h: &mut Harness<'static, App>, c| h.state_mut().session.transport(c);
    transport(&mut h, TransientCommand::Play);
    let mut steps = run(&mut h, 40);
    steps.dedup();
    let seen: Vec<i32> = steps.into_iter().filter(|s| *s >= 0).collect();
    assert!(seen.len() > 5, "{seen:?}");
    assert!(seen.windows(2).all(|w| w[1] > w[0]), "{seen:?}");
    transport(&mut h, TransientCommand::Stop);
    let after = run(&mut h, 600);
    assert_eq!(after.last(), Some(&-1));
    assert!(!h.state().faces.moving(), "silent, and still drawing");
}
