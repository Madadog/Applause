//! **A recording is on the timeline from the moment it begins**: a red clip with
//! the sound or the notes that have arrived, and the same notes in the roll.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_session::{Player, RawMidi};
use applause_studio::theme::{self, Theme};
use applause_studio::{app, App, Intent};
use applause_time::MusicalTime;
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
use egui_kittest::kittest::Queryable;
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

const VOICE: TrackId = TrackId(1);
const KEYS: TrackId = TrackId(2);
const QUIET: TrackId = TrackId(3);
const BLOCK: usize = 256;

struct Rig {
    h: Harness<'static, App>,
    player: Player,
    input: Box<dyn FnMut(f32)>,
    played: usize,
}

impl Rig {
    /// A voice and keys, both armed, and a third track that is not; the keys
    /// have a clip already, and it is open in the roll.
    fn new(theme: Theme, size: egui::Vec2) -> Self {
        let mut a = App::new();
        a.settings.theme = theme;
        a.mixer = false;
        a.freeze_meters = true;
        let add = |id, kind, name: &str| -> Command {
            let name = name.into();
            TrackCommand::Add { id, kind, name }.into()
        };
        let arm = |id| -> Command { TrackCommand::SetArm { id, arm: true }.into() };
        a.session.edit_all([
            add(VOICE, TrackKind::Audio, "Voice"),
            add(KEYS, TrackKind::Midi, "Keys"),
            add(QUIET, TrackKind::Audio, "Guitar"),
            arm(VOICE),
            arm(KEYS),
            ClipCommand::AddMidi {
                track: KEYS,
                clip: ClipId(90),
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT,
            }
            .into(),
        ]);
        a.session.set_inputs(vec![0]);
        let cfg = applause_session::Config {
            max_in_channels: 1,
            ..*a.session.config()
        };
        let (player, mut line) = a.session.open_device_by_hand(cfg);
        let h = Harness::builder()
            .with_size(size)
            .wgpu_setup(WgpuSetup::Existing(gpu()))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
        app::setup(&h.ctx);
        let mut rig = Self {
            h,
            player,
            input: Box::new(move |s| {
                let _ = line.push(s);
            }),
            played: 0,
        };
        rig.run(0.1);
        rig
    }

    fn roll(&mut self) -> &mut Self {
        let mut sel = applause_edit::Selection::new();
        sel.select_clip(KEYS, ClipId(90));
        self.h.state_mut().dispatch(vec![
            Intent::Cursor(vec![applause_edit::action::Edit::Selection(sel)]),
            Intent::act("view.editor-split"),
        ]);
        self
    }

    fn roll_it(&mut self) {
        let s = &mut self.h.state_mut().session;
        s.transport(TransientCommand::SetRecording { recording: true });
        s.transport(TransientCommand::Play);
    }

    fn run(&mut self, seconds: f32) {
        for n in 0..(seconds * 48_000.0) as usize / BLOCK {
            for _ in 0..BLOCK {
                let t = (self.played % 24_000) as f32 / 48_000.0;
                let s = (t * 1_400.0).sin() * (-t * 7.0).exp() * 0.8;
                (self.input)(s);
                self.played += 1;
            }
            self.player.play(&mut [0.0; BLOCK * 2], 2, 48_000.0);
            self.h.state_mut().session.poll();
            if n % 8 == 0 {
                self.h.step();
            }
        }
        self.h.step();
    }

    fn key(&mut self, status: u8, pitch: u8) {
        self.h.state_mut().session.write_midi(RawMidi {
            frame: 0,
            data: [status, pitch, 100],
            len: 3,
        });
    }

    /// Everything that has been played has been seen.
    fn settle(&mut self) {
        for _ in 0..2_000 {
            let s = &mut self.h.state_mut().session;
            s.poll();
            let end = |t| {
                let g = s.growing().iter().find(|g| g.track == t);
                g.map_or(0, |g| (g.start() + g.len()).0)
            };
            // The keys are as long as the song has played.
            if end(VOICE) > 0 && (end(VOICE) - end(KEYS)).abs() <= 2 {
                self.h.step();
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("{:?}", self.h.state().session.growing());
    }

    /// How many pixels of the picture are as red as a recording's edge.
    fn red(&mut self) -> usize {
        let hot = theme::DARK.arm_on;
        let picture = self.h.render().unwrap();
        let near = |a: u8, b: u8| a.abs_diff(b) < 12;
        picture
            .pixels()
            .filter(|p| near(p.0[0], hot.r()) && near(p.0[1], hot.g()) && near(p.0[2], hot.b()))
            .count()
    }
}

#[test]
fn a_recording_grows_on_its_track_and_is_gone_when_it_is_a_clip() {
    let mut rig = Rig::new(Theme::Dark, egui::vec2(1000.0, 500.0));
    let before = rig.red();
    rig.roll_it();
    rig.run(0.5);
    rig.settle();
    let half = rig.red();
    assert!(half > before + 200, "{before} then {half}");
    rig.run(1.0);
    rig.settle();
    let more = rig.red();
    assert!(more > half + 100, "{half} then {more}: it did not grow");

    let s = &mut rig.h.state_mut().session;
    s.transport(TransientCommand::Stop);
    s.transport(TransientCommand::SetRecording { recording: false });
    for _ in 0..2_000 {
        rig.run(0.01);
        if rig.h.state().session.growing().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let doc = rig.h.state().session.document();
    assert_eq!(doc.tracks[0].audio_clips.len(), 1);
    assert_eq!(rig.red(), before, "only the two arm buttons are red again");
}

/// With Layers chosen beside Record, what is played goes into the clip that is
/// open in the roll, and the voice onto a track of its own.
#[test]
fn layers_are_chosen_beside_record_and_go_into_what_is_open() {
    let mut rig = Rig::new(Theme::Dark, egui::vec2(1280.0, 640.0));
    rig.roll().run(0.1);
    rig.h.get_by_label("Takes").click();
    rig.h.run_steps(3);
    rig.h.get_by_label_contains("Layers — ").click();
    rig.h.run_steps(3);
    assert_eq!(rig.h.state().session.prefs().passes, applause_model::Passes::Layers);
    assert!(rig.h.query_by_label("Layers").is_some(), "the bar says so");

    for pitch in [60, 64] {
        rig.h.get_by_label("Record").click();
        rig.h.run_steps(2);
        rig.h.get_by_label("▶").click();
        rig.h.run_steps(2);
        rig.run(0.1);
        rig.key(0x90, pitch);
        rig.run(0.2);
        rig.key(0x80, pitch);
        rig.run(0.1);
        rig.h.state_mut().session.finish_recording();
        rig.h.run_steps(2);
    }
    let doc = rig.h.state().session.document();
    let keys = doc.track(KEYS).unwrap();
    assert_eq!((keys.clips.len(), keys.clips[0].id, keys.clips[0].notes.len()), (1, ClipId(90), 2));
    let voices: Vec<&str> = (doc.tracks.iter())
        .filter(|t| !t.audio_clips.is_empty())
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(voices, ["Voice", "Voice 2"]);
}

fn recording(theme: Theme) -> Rig {
    let mut rig = Rig::new(theme, egui::vec2(1100.0, 640.0));
    rig.roll().run(0.1);
    rig.roll_it();
    for (n, pitch) in [60u8, 64, 67, 72, 71, 67].into_iter().enumerate() {
        rig.key(0x90, pitch);
        rig.run(0.2);
        if n < 5 {
            rig.key(0x80, pitch);
        }
        rig.run(0.1);
    }
    rig.settle();
    rig
}

#[test]
fn what_a_recording_looks_like() {
    recording(Theme::Dark).h.snapshot("recording");
}

#[test]
fn what_it_looks_like_in_the_light() {
    recording(Theme::Light).h.snapshot("recording_light");
}
