//! **What the looper looks like**: loops of every kind in every state, dark
//! and light.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_edit::action::Edit;
use applause_model::clip::AudioSource;
use applause_model::ids::{LoopId, NoteId, ProcessorId, TrackId};
use applause_model::looper::{LaunchOn, Layer, Loop, LoopCommand, LooperPrefs, Material};
use applause_model::note::Note;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, PrefsCommand};
use applause_session::{LoopAsk, RawMidi};
use applause_studio::looper::{Does, Pad, Press};
use applause_studio::theme::Theme;
use applause_studio::{app, App, Intent};
use applause_time::MusicalTime;
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
use egui_kittest::{kittest::Queryable, Harness};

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

/// A little audio file, two seconds of a pluck on every beat.
fn wav(path: &std::path::Path, every: usize) {
    let data: Vec<u8> = (0..96_000)
        .map(|i| {
            let since = (i % every) as f32 / 48_000.0;
            let s = (since * 900.0).sin() * (-since * 9.0).exp();
            (s * 26_000.0) as i16
        })
        .flat_map(i16::to_le_bytes)
        .collect();
    let word = |n: usize| (n as u32).to_le_bytes();
    let mut b = b"RIFF".to_vec();
    b.extend(word(36 + data.len()));
    b.extend(b"WAVEfmt ");
    b.extend(word(16));
    b.extend([1, 0, 1, 0]); // PCM, mono
    b.extend(word(48_000));
    b.extend(word(96_000));
    b.extend([2, 0, 16, 0]);
    b.extend(b"data");
    b.extend(word(data.len()));
    b.extend(data);
    std::fs::write(path, b).unwrap();
}

const GUITAR: TrackId = TrackId(1);
const KEYS: TrackId = TrackId(2);
const BASS: TrackId = TrackId(3);

/// Three tracks in the middle of a performance: a guitar of three layers going
/// round, keys being recorded on top of, a bass whose next loop is two beats
/// away, and the pictures of what is not playing.
fn performing(theme: Theme) -> Harness<'static, App> {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, every: usize| {
        let path = dir.path().join(name);
        wav(&path, every);
        AudioSource::File(path)
    };
    let (slow, fast) = (file("Slow.wav", 24_000), file("Fast.wav", 8_000));
    let bar = MusicalTime::BEAT * 4;
    let audio = |source: &AudioSource| {
        let material = Material::Audio {
            source: source.clone(),
            offset_samples: 0,
            bpm: 120.0,
        };
        Layer::new(bar, material)
    };
    let mut n = 0;
    let mut notes = |all: &[(f64, f64, u8)], len: MusicalTime| {
        let notes = all.iter().map(|(at, long, pitch)| {
            n += 1;
            Note {
                id: NoteId(n),
                pitch: *pitch,
                start: MusicalTime::from_beats(*at),
                len: MusicalTime::from_beats(*long),
                velocity: 0.8,
                expression: Default::default(),
            }
        });
        Layer::new(len, Material::Notes(notes.collect()))
    };

    let mut app = App::new();
    app.settings.theme = theme;
    app.mixer = false;
    let cfg = *app.session.config();
    let (mut player, _) = app.session.open_device_by_hand(cfg);
    let mut guitar = Loop::new(LoopId(1), 0, audio(&slow));
    guitar.push(audio(&fast));
    guitar.push(Layer {
        reversed: true,
        gain_db: -6.0,
        ..audio(&slow)
    });
    guitar.name = Some("Verse riff".into());
    let mut chorus = Loop::new(LoopId(2), 1, audio(&fast));
    chorus.len = bar * 2;
    let chords = [
        (0.0, 3.5, 48),
        (0.0, 3.5, 55),
        (0.0, 3.5, 64),
        (4.0, 3.5, 53),
        (4.0, 3.5, 57),
        (4.0, 3.5, 60),
    ];
    let keys = Loop::new(LoopId(3), 0, notes(&chords, bar * 2));
    let line = [
        (0.0, 0.9, 36),
        (1.5, 0.4, 36),
        (2.0, 0.9, 43),
        (3.0, 0.9, 41),
    ];
    let bass = Loop::new(LoopId(4), 0, notes(&line, bar));
    let walk = [
        (0.0, 1.0, 36),
        (1.0, 1.0, 38),
        (2.0, 1.0, 40),
        (3.0, 1.0, 43),
    ];
    let next = Loop::new(LoopId(5), 1, notes(&walk, bar));
    let add = |id, kind, name: &str| -> Command {
        let name = name.into();
        TrackCommand::Add { id, kind, name }.into()
    };
    let play_it = |track: TrackId| -> Command {
        PluginCommand::Insert {
            track,
            slot: PluginSlot::Instrument,
            id: ProcessorId(track.get()),
            plugin: PluginRef::Builtin(BuiltinId::PolySynth),
        }
        .into()
    };
    let put = |track, item| -> Command {
        let item = Box::new(item);
        LoopCommand::Put { track, item }.into()
    };
    let s = &mut app.session;
    s.edit_all([
        add(GUITAR, TrackKind::Audio, "Guitar"),
        add(KEYS, TrackKind::Midi, "Keys"),
        add(BASS, TrackKind::Midi, "Bass"),
        play_it(KEYS),
        play_it(BASS),
        put(GUITAR, guitar),
        put(GUITAR, chorus),
        put(KEYS, keys),
        put(BASS, bass),
        put(BASS, next),
    ]);
    app.settings.loop_pads = vec![Pad {
        press: Press::Cc(64),
        does: Does::Action("looper.press".into()),
    }];
    let mut sel = applause_edit::Selection::new();
    sel.select_track(KEYS);
    app.dispatch(vec![
        Intent::Cursor(vec![Edit::Selection(sel)]),
        Intent::act("view.toggle-looper"),
    ]);
    app.freeze_meters = true;
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .wgpu_setup(WgpuSetup::Existing(gpu()))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    app::setup(&h.ctx);
    h.run_steps(2);
    let mut play = |h: &mut Harness<'static, App>, beats: f64| {
        let mut left = (beats * 24_000.0).round() as usize;
        while left > 0 {
            let frames = left.min(480);
            player.play(&mut vec![0.0; frames * 2], 2, 48_000.0);
            h.state_mut().session.poll();
            left -= frames;
        }
    };
    let key = |h: &mut Harness<'static, App>, pitch: u8, on: bool| {
        let data = [0x90, pitch, if on { 100 } else { 0 }];
        let (frame, len) = (0, 3);
        let s = &mut h.state_mut().session;
        s.write_midi(RawMidi { frame, data, len });
    };
    let ask = |h: &mut Harness<'static, App>, ask: LoopAsk| {
        h.state_mut().session.looper(ask).unwrap();
    };
    ask(&mut h, LoopAsk::Scene(0));
    play(&mut h, 8.0);
    let looper = LooperPrefs {
        launch: LaunchOn::Beat,
        ..LooperPrefs::default()
    };
    let prefer = |h: &mut Harness<'static, App>, looper| {
        let s = &mut h.state_mut().session;
        s.prefer(PrefsCommand::SetLooper { looper });
    };
    prefer(&mut h, looper);
    ask(&mut h, LoopAsk::Overdub(KEYS));
    for (pitch, beats) in [(72, 0.5), (74, 0.5), (76, 1.0)] {
        play(&mut h, 0.25);
        key(&mut h, pitch, true);
        play(&mut h, beats);
        key(&mut h, pitch, false);
    }
    prefer(&mut h, LooperPrefs::default());
    let (track, slot) = (BASS, 1);
    ask(&mut h, LoopAsk::Launch { track, slot });
    play(&mut h, 0.1);
    h.run_steps(2);
    // What is on disk has been read.
    drop(dir);
    h
}

#[test]
fn a_performance_in_the_dark() {
    performing(Theme::Dark).snapshot("looper-dark");
}

#[test]
fn a_performance_in_the_light() {
    performing(Theme::Light).snapshot("looper-light");
}

#[test]
fn a_slots_menu() {
    let mut h = performing(Theme::Dark);
    h.get_by_label_contains("Slot 1 of Guitar:")
        .click_secondary();
    h.run_steps(4);
    h.snapshot("looper-menu");
}

#[test]
fn what_can_be_set_up() {
    let mut h = performing(Theme::Dark);
    h.get_by_label("Set Up").click();
    h.run_steps(4);
    h.snapshot("looper-setup");
}
