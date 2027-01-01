//! **The hits of a recording moved by hand**: the lines on a clip, a drag of one, a
//! double-click, and what they look like.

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

/// When each hit is played, in beats: three of them are off.
const PLAYED: [f64; 7] = [0.5, 1.0, 1.58, 2.0, 2.45, 3.1, 3.5];
const KIT: (TrackId, ClipId) = (TrackId(1), ClipId(11));
const ROOM: (TrackId, ClipId) = (TrackId(2), ClipId(21));

fn drums(ring: f32) -> Vec<f32> {
    let mut x = vec![0.0; 4 * 24_000];
    for beat in PLAYED {
        let at = (beat * 24_000.0) as usize;
        for (i, x) in x[at..].iter_mut().enumerate() {
            let t = i as f32 / 48_000.0;
            *x += 0.7 * (-t * ring).exp() * (t * 9_000.0).sin();
        }
    }
    x
}

fn rig(both: bool) -> Harness<'static, App> {
    let mut a = App::new();
    a.settings.theme = Theme::Dark;
    a.mixer = false;
    a.freeze_meters = true;
    let mut sel = applause_edit::Selection::new();
    for (take, (track, clip), name, ring) in [(1, KIT, "Kit", 30.0), (2, ROOM, "Room", 14.0)] {
        a.session.adopt_take(take, vec![drums(ring)]);
        a.session.edit(TrackCommand::Add { id: track, kind: TrackKind::Audio, name: name.into() });
        a.session.edit(ClipCommand::AddAudio {
            track,
            clip,
            source: AudioSource::Take(take),
            start: MusicalTime::BEAT,
            len: MusicalTime::BEAT * 4,
            offset_samples: 0,
        });
        if both {
            sel.add_clip(track, clip);
        }
    }
    a.view.row_h = ROW;
    a.view.px_per_beat = BEAT;
    a.dispatch(vec![
        Intent::cursor(applause_edit::action::Edit::Selection(sel)),
        Intent::act("view.toggle-timing"),
    ]);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 620.0))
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

fn clip(h: &Harness<'static, App>, (track, id): (TrackId, ClipId)) -> AudioClip {
    let t = h.state().session.document().track(track).unwrap();
    t.audio_clips.iter().find(|c| c.id == id).unwrap().clone()
}

/// A beat of the first clip's recording, on the lower half of its row.
fn at(beat: f64) -> Pos2 {
    pos2(X0 + (1.0 + beat as f32) * BEAT, Y0 + ROW * 0.7)
}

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

/// Where each place that is held is in the recording and where it is heard, in beats.
fn held(c: &AudioClip) -> Vec<(f64, f64)> {
    let beats = |s: f64| (s * 200.0).round() / 100.0;
    c.timing.held().iter().map(|h| (beats(h.at), beats(h.to))).collect()
}

#[test]
fn a_hit_goes_to_the_grid_and_those_beside_it_stay() {
    let mut h = rig(false);
    let depth = h.state().session.history().depth().0;
    let (from, to) = (at(1.58), at(1.51));
    go(&mut h, from, to);
    drop(&mut h, to);
    assert_eq!(held(&clip(&h, KIT)), [(1.0, 1.0), (1.58, 1.5), (2.0, 2.0)]);
    assert!(clip(&h, ROOM).timing.is_empty());
    assert_eq!(h.state().session.history().depth().0, depth + 1);
    // The clip is where it was, and as long.
    assert_eq!(clip(&h, KIT).start, MusicalTime::BEAT);
    // It cannot be brought past the next one.
    go(&mut h, at(1.5), at(2.6));
    drop(&mut h, at(2.6));
    assert_eq!(held(&clip(&h, KIT))[1], (1.58, 1.98));
    // Let go of, it is where the two about it have it.
    twice(&mut h, at(1.98));
    assert_eq!(held(&clip(&h, KIT)), [(1.0, 1.0), (2.0, 2.0)]);
}

#[test]
fn clips_that_are_selected_together_are_moved_together() {
    let mut h = rig(true);
    let (from, to) = (at(3.1), at(3.0));
    go(&mut h, from, to);
    drop(&mut h, to);
    let (kit, room) = (clip(&h, KIT), clip(&h, ROOM));
    assert_eq!(held(&kit), [(2.45, 2.45), (3.1, 3.0), (3.5, 3.5)]);
    assert_eq!(kit.timing, room.timing);
}

#[test]
fn without_the_switch_the_clip_is_moved_as_ever() {
    let mut h = rig(false);
    h.state_mut().dispatch(vec![Intent::act("view.toggle-timing")]);
    h.run_steps(2);
    go(&mut h, at(1.58), at(2.58));
    drop(&mut h, at(2.58));
    assert_eq!(clip(&h, KIT).start, MusicalTime::BEAT * 2);
    assert!(clip(&h, KIT).timing.is_empty());
}

#[test]
fn what_they_look_like() {
    let mut h = rig(true);
    for (from, to) in [(1.58, 1.5), (2.45, 2.5)] {
        go(&mut h, at(from), at(to));
        drop(&mut h, at(to));
        settle(&mut h);
    }
    go(&mut h, at(3.1), at(3.03));
    h.snapshot("moments");
}
