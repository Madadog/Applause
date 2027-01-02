//! **The notes of a recorded voice where the piano roll is**: seen once they have been
//! heard, dragged to a key, cut, put back, and kept from the keys of the arrangement.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_edit::focus::Focus;
use applause_model::clip::{AudioClip, AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_studio::theme::Theme;
use applause_studio::{app, voice_roll, App, Intent};
use applause_time::MusicalTime;
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
use egui::{Key, Modifiers, Pos2};
use egui_kittest::Harness;

/// One device for every harness here: see `gpu` in `tests/snapshot.rs`.
fn gpu() -> WgpuSetupExisting {
    static GPU: OnceLock<WgpuSetupExisting> = OnceLock::new();
    GPU.get_or_init(|| {
        let mut setup = egui_kittest::wgpu::default_wgpu_setup();
        if let WgpuSetup::CreateNew(new) = &mut setup {
            let backends = &mut new.instance_descriptor.backends;
            backends.remove(eframe::wgpu::Backends::GL);
        }
        let instance = pollster::block_on(setup.new_instance());
        let cfg = WgpuConfiguration {
            wgpu_setup: setup,
            ..Default::default()
        };
        let options = RendererOptions::PREDICTABLE;
        let state = pollster::block_on(RenderState::create(&cfg, &instance, None, options));
        let state = state.expect("something to draw the snapshots with");
        WgpuSetupExisting {
            instance,
            adapter: state.adapter,
            device: state.device,
            queue: state.queue,
        }
    })
    .clone()
}

const TRACK: TrackId = TrackId(1);
const CLIP: ClipId = ClipId(11);
/// What is sung, each for a second and with some wavering, as MIDI counts.
const NOTES: [f64; 4] = [57.3, 59.75, 62.35, 61.0];

fn voice() -> Vec<f32> {
    let mut turn = 0.0f64;
    (0..4 * 48_000)
        .map(|k| {
            let t = k as f64 / 48_000.0;
            let note = NOTES[k / 48_000] + 0.25 * (std::f64::consts::TAU * 5.0 * t).sin();
            turn = (turn + 440.0 * 2f64.powf((note - 69.0) / 12.0) / 48_000.0).fract();
            let part = |h: i32| (std::f64::consts::TAU * turn * f64::from(h)).sin() / f64::from(h);
            ((1..11).map(part).sum::<f64>() * 0.2) as f32
        })
        .collect()
}

/// The recording alone in its song, opened as a double-click on it does.
fn rig() -> Harness<'static, App> {
    rig_of(voice())
}

fn rig_of(voice: Vec<f32>) -> Harness<'static, App> {
    let mut a = App::new();
    a.settings.theme = Theme::Dark;
    a.mixer = false;
    a.freeze_meters = true;
    a.session.adopt_take(1, vec![voice]);
    a.session.edit(TrackCommand::Add { id: TRACK, kind: TrackKind::Audio, name: "Voice".into() });
    a.session.edit(ClipCommand::AddAudio {
        track: TRACK,
        clip: CLIP,
        source: AudioSource::Take(1),
        start: MusicalTime::BEAT * 4,
        len: MusicalTime::BEAT * 8,
        offset_samples: 0,
    });
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(TRACK, CLIP);
    a.dispatch(vec![
        Intent::cursor(applause_edit::action::Edit::Selection(sel)),
        Intent::act("view.open-piano"),
    ]);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 560.0))
        .wgpu_setup(WgpuSetup::Existing(gpu()))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    app::setup(&h.ctx);
    h.run_steps(3);
    settle(&mut h);
    h
}

fn settle(h: &mut Harness<'static, App>) {
    while h.state().session.stretching() {
        std::thread::sleep(std::time::Duration::from_millis(2));
        h.step();
    }
    h.run_steps(2);
}

fn clip(h: &Harness<'static, App>) -> AudioClip {
    h.state().session.document().track(TRACK).unwrap().audio_clips[0].clone()
}

/// What was changed: when in the recording it begins, and how far it is moved.
fn sung(h: &Harness<'static, App>) -> Vec<(f64, f32)> {
    let sung = clip(h).timing.sung().to_vec();
    sung.iter().map(|s| ((s.from * 10.0).round() / 10.0, s.by)).collect()
}

/// Where that second of the recording is, at that pitch.
fn at(h: &Harness<'static, App>, second: f64, pitch: f32) -> Pos2 {
    use egui_kittest::kittest::Queryable;
    let canvas = h.get_by_label("Notes of the recording").rect();
    let a = h.state();
    let x = a.roll_time().x_of(MusicalTime::from_beats(4.0 + second * 2.0));
    canvas.min + egui::vec2(x, a.voice_roll.pitch.y_sounding(pitch, canvas.height()))
}

fn go(h: &mut Harness<'static, App>, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    // A few pixels have to be passed before it is a drag and not a click.
    for to in [from + egui::vec2(0.0, -8.0), to, to] {
        h.hover_at(to);
        h.step();
    }
}

fn drop(h: &mut Harness<'static, App>, to: Pos2) {
    h.drop_at(to);
    h.run_steps(2);
}

fn twice(h: &mut Harness<'static, App>, at: Pos2) {
    h.hover_at(at);
    h.step();
    for pressed in [true, false, true, false] {
        let button = egui::PointerButton::Primary;
        let modifiers = egui::Modifiers::NONE;
        let event = egui::Event::PointerButton { pos: at, button, pressed, modifiers };
        h.input_mut().events.push(event);
    }
    h.run_steps(3);
}

fn press(h: &mut Harness<'static, App>, mods: Modifiers, key: Key) {
    h.key_press_modifiers(mods, key);
    h.run_steps(2);
}

#[test]
fn a_note_is_dragged_to_a_key_and_the_others_stay() {
    let mut h = rig();
    assert_eq!(h.state().voice_target(), Some((TRACK, CLIP)));
    h.snapshot("voice-roll");
    let depth = h.state().session.history().depth().0;
    // The second of them, which is a little under a C, to the one over it.
    let (from, to) = (at(&h, 1.5, 59.75), at(&h, 1.5, 61.1));
    go(&mut h, from, to);
    h.snapshot("voice-roll-drag");
    assert!(sung(&h).is_empty());
    drop(&mut h, to);
    let now = sung(&h);
    assert!(now.len() == 1 && now[0].0 == 1.0 && (now[0].1 - 1.25).abs() < 0.06, "{now:?}");
    assert_eq!(h.state().session.history().depth().0, depth + 1);
    settle(&mut h);
    // Twice on it puts it back, and twice again on the nearest key.
    let over = at(&h, 1.5, 61.0);
    twice(&mut h, over);
    assert!(sung(&h).is_empty());
    let over = at(&h, 1.5, 59.75);
    twice(&mut h, over);
    assert!((sung(&h)[0].1 - 0.25).abs() < 0.06, "{:?}", sung(&h));
}

#[test]
fn all_of_them_go_to_the_scale_by_a_button_and_are_held_steady() {
    use egui_kittest::kittest::Queryable;
    let mut h = rig();
    h.get_by_label("Onto the Keys").click();
    h.run_steps(3);
    let now = sung(&h);
    assert!(now.len() >= 3, "{now:?}");
    for (from, by) in now {
        let meant = NOTES[from as usize];
        assert!((f64::from(by) - (meant.round() - meant)).abs() < 0.06, "{from}: {by}");
    }
    settle(&mut h);
    h.snapshot("voice-roll-tuned");
    h.get_by_label("As It Was Sung").click();
    h.run_steps(3);
    assert!(clip(&h).timing.is_plain());
}

#[test]
fn the_keys_are_for_the_notes_and_not_for_the_clip() {
    let mut h = rig();
    let on = at(&h, 2.5, 62.35);
    h.hover_at(on);
    h.step();
    h.drag_at(on);
    h.step();
    drop(&mut h, on);
    assert_eq!(h.state().driver.edit.focus, Focus::Panel(voice_roll::PANEL));
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(sung(&h), [(2.0, 1.0)]);
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert!(clip(&h).timing.is_plain());
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(clip(&h).id, CLIP);
}

/// The notes of the clip after it are seen too, and one of them is dragged as any is.
#[test]
fn a_note_of_the_clip_beside_it_is_dragged_as_well() {
    let mut h = rig();
    let next = ClipId(12);
    h.state_mut().session.edit(ClipCommand::AddAudio {
        track: TRACK,
        clip: next,
        source: AudioSource::Take(1),
        start: MusicalTime::BEAT * 12,
        len: MusicalTime::BEAT * 8,
        offset_samples: 0,
    });
    h.state_mut().dispatch(vec![Intent::act("view.zoom-out"), Intent::act("view.zoom-out")]);
    h.run_steps(3);
    assert_eq!(h.state().voice_target(), Some((TRACK, CLIP)));
    h.snapshot("voice-roll-beside");
    // The third note of the second clip, a second of which is two beats.
    let (from, to) = (at(&h, 6.5, 62.35), at(&h, 6.5, 64.0));
    go(&mut h, from, to);
    drop(&mut h, to);
    assert_eq!(h.state().voice_target(), Some((TRACK, next)));
    assert!(sung(&h).is_empty(), "the first clip was changed");
    let track = h.state().session.document().track(TRACK).unwrap();
    let other = track.audio_clips.iter().find(|c| c.id == next).unwrap();
    let now = other.timing.sung();
    assert!(now.len() == 1 && now[0].by > 1.0, "{now:?}");
}

/// What is only touched in passing has a box to take hold of as well, and not only a line.
#[test]
fn a_note_of_a_twentieth_of_a_second_is_dragged_too() {
    let mut short = vec![0.0f32; 4 * 48_000];
    // The third note, and of that no more than this.
    let part = 2 * 48_000 + 12_000..2 * 48_000 + 14_880;
    short[part.clone()].copy_from_slice(&voice()[part]);
    let mut h = rig_of(short);
    let (from, to) = (at(&h, 2.28, 62.35), at(&h, 2.28, 64.0));
    go(&mut h, from, to);
    drop(&mut h, to);
    let now = sung(&h);
    assert!(now.len() == 1 && now[0].1 > 1.0, "{now:?}");
}

/// With several clips selected and no note picked, the buttons are for all of them.
#[test]
fn what_is_done_to_no_note_in_particular_is_done_to_every_selected_clip() {
    use egui_kittest::kittest::Queryable;
    let mut h = rig();
    let next = ClipId(12);
    h.state_mut().session.edit(ClipCommand::AddAudio {
        track: TRACK,
        clip: next,
        source: AudioSource::Take(1),
        start: MusicalTime::BEAT * 20,
        len: MusicalTime::BEAT * 8,
        offset_samples: 0,
    });
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(TRACK, CLIP);
    sel.add_clip(TRACK, next);
    h.state_mut().dispatch(vec![Intent::cursor(applause_edit::action::Edit::Selection(sel))]);
    h.run_steps(3);
    assert!(h.query_by_label("2 clips").is_some());
    let changed = |h: &Harness<'static, App>| -> Vec<usize> {
        let track = h.state().session.document().track(TRACK).unwrap();
        track.audio_clips.iter().map(|c| c.timing.sung().len()).collect()
    };
    h.get_by_label("Onto the Keys").click();
    h.run_steps(3);
    assert!(changed(&h).iter().all(|n| *n >= 3), "{:?}", changed(&h));
    settle(&mut h);
    h.get_by_label("As It Was Sung").click();
    h.run_steps(3);
    assert_eq!(changed(&h), [0, 0]);
}
