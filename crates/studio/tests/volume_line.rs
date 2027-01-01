//! **The volume line of a recording drawn by hand**: a point made, moved and taken away, and
//! what it looks like.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_model::clip::{AudioClip, AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_studio::theme::Theme;
use applause_studio::{app, App, Intent};
use applause_time::MusicalTime;
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
use egui::{pos2, Pos2};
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

/// Where the arrangement's canvas begins in the window. See `ARR_X0` in
/// `tests/interaction.rs`.
const X0: f32 = 184.0 + applause_studio::sidebar_tabs::RAIL_W;
const Y0: f32 = 61.0 + applause_studio::arrange::top_h(true, true, true);
const ROW: f32 = 90.0;
const BEAT: f32 = 120.0;

const VOICE: (TrackId, ClipId) = (TrackId(1), ClipId(11));

/// Two words, the second one softer.
fn words() -> Vec<f32> {
    let word = |t: f32, from: f32, to: f32| {
        let (a, b) = ((t - from).max(0.0) * 30.0, (to - t).max(0.0) * 30.0);
        a.min(1.0) * b.min(1.0) * (t * 1500.0).sin()
    };
    let at = |i: usize| i as f32 / 48_000.0;
    (0..4 * 24_000).map(at).map(|t| 0.6 * word(t, 0.1, 0.9) + 0.12 * word(t, 1.1, 1.9)).collect()
}

fn rig(switch: bool) -> Harness<'static, App> {
    let mut a = App::new();
    a.settings.theme = Theme::Dark;
    a.mixer = false;
    a.freeze_meters = true;
    a.session.adopt_take(1, vec![words()]);
    let (track, clip) = VOICE;
    let kind = TrackKind::Audio;
    a.session.edit(TrackCommand::Add { id: track, kind, name: "Voice".into() });
    a.session.edit(ClipCommand::AddAudio {
        track,
        clip,
        source: AudioSource::Take(1),
        start: MusicalTime::BEAT,
        len: MusicalTime::BEAT * 4,
        offset_samples: 0,
    });
    a.view.row_h = ROW;
    a.view.px_per_beat = BEAT;
    a.dispatch(switch.then(|| Intent::act("view.toggle-levels")).into_iter().collect());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 620.0))
        .wgpu_setup(WgpuSetup::Existing(gpu()))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    app::setup(&h.ctx);
    h.run_steps(3);
    h
}

fn clip(h: &Harness<'static, App>, (track, id): (TrackId, ClipId)) -> AudioClip {
    let t = h.state().session.document().track(track).unwrap();
    t.audio_clips.iter().find(|c| c.id == id).unwrap().clone()
}

/// A beat of the recording, so far down its row.
fn at(beat: f64, y: f32) -> Pos2 {
    pos2(X0 + (1.0 + beat as f32) * BEAT, Y0 + y)
}

/// Where the line is that nothing was done to.
const LEVEL: f32 = 28.5;

fn go(h: &mut Harness<'static, App>, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    // A few pixels have to be passed before it is a drag and not a click.
    for to in [from + egui::vec2(12.0, 0.0), to, to] {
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

/// The points of it, in beats and decibels.
fn points(c: &AudioClip) -> Vec<(f64, f32)> {
    c.levels.points().iter().map(|p| ((p.at * 20.0).round() / 10.0, p.db)).collect()
}

#[test]
fn a_press_on_the_line_makes_a_point_and_a_double_click_takes_it_away() {
    let mut h = rig(true);
    let depth = h.state().session.history().depth().0;
    go(&mut h, at(1.0, LEVEL), at(1.0, LEVEL + 15.0));
    drop(&mut h, at(1.0, LEVEL + 15.0));
    let made = points(&clip(&h, VOICE));
    assert_eq!(made.len(), 1, "{made:?}");
    assert!(made[0].0 == 1.0 && (-20.0..-3.0).contains(&made[0].1), "{made:?}");
    assert_eq!(h.state().session.history().depth().0, depth + 1);
    // The clip is where it was.
    assert_eq!(clip(&h, VOICE).start, MusicalTime::BEAT);
    // All of it is down there now: a second point, and the first is brought up, but not past it.
    go(&mut h, at(2.0, LEVEL + 15.0), at(2.0, LEVEL - 10.0));
    drop(&mut h, at(2.0, LEVEL - 10.0));
    go(&mut h, at(1.0, LEVEL + 15.0), at(3.0, LEVEL));
    drop(&mut h, at(3.0, LEVEL));
    let two = points(&clip(&h, VOICE));
    assert!(two.len() == 2 && two[0].0 == 2.0 && two[0].1.abs() < 1.5, "{two:?}");
    assert!(two[1].1 > 2.0, "{two:?}");
    twice(&mut h, at(2.0, LEVEL - 10.0));
    assert_eq!(points(&clip(&h, VOICE)).len(), 1);
}

#[test]
fn without_the_switch_the_clip_is_moved_as_ever() {
    let mut h = rig(false);
    go(&mut h, at(1.0, LEVEL), at(2.0, LEVEL));
    drop(&mut h, at(2.0, LEVEL));
    assert_eq!(clip(&h, VOICE).start, MusicalTime::BEAT * 2);
    assert!(clip(&h, VOICE).levels.is_empty());
}

#[test]
fn what_it_looks_like() {
    let mut h = rig(true);
    for (beat, down) in [(0.3, 8.0), (1.7, 8.0)] {
        let from = if beat < 1.0 { LEVEL } else { LEVEL + 8.0 };
        go(&mut h, at(beat, from), at(beat, LEVEL + down));
        drop(&mut h, at(beat, LEVEL + down));
    }
    go(&mut h, at(2.3, LEVEL + 8.0), at(2.3, LEVEL - 11.0));
    h.snapshot("volume-line");
}
