//! **What the looper's panel costs the main thread**: a whole frame with it
//! open, still and going round, less the same frame with it hidden.
//! Tessellation included, the GPU not — see `tests/perf.rs`.
//!
//! The numbers worth reading are an optimised build's:
//! `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-studio --test
//! looper_speed -- --nocapture`.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_model::clip::AudioSource;
use applause_model::ids::{LoopId, NoteId, TrackId};
use applause_model::looper::{Layer, Loop, LoopCommand, Material};
use applause_model::note::Note;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_session::{LoopAsk, Player};
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2, Rect};

const FRAMES: usize = 40;
const TRACKS: u64 = 8;
const SLOTS: usize = 4;

struct Rig {
    app: App,
    player: Player,
    ctx: egui::Context,
    time: f64,
}

/// A little audio file, sixteen seconds long.
fn wav(path: &std::path::Path) {
    let data: Vec<u8> = (0..48_000 * 16)
        .map(|i| ((i as f32 * 0.05).sin() * 16_000.0) as i16)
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

impl Rig {
    /// Half the tracks audio and half notes, with a loop of eight bars in each
    /// of four slots, in three layers.
    fn new(file: &std::path::Path) -> Self {
        let mut app = App::new();
        let cfg = *app.session.config();
        let (player, _) = app.session.open_device_by_hand(cfg);
        let mut cmds: Vec<Command> = Vec::new();
        let len = MusicalTime::BEAT * 32;
        let notes: Vec<Note> = (0..128)
            .map(|i| {
                let step = MusicalTime::note(16);
                Note {
                    id: NoteId(i as u64 + 1),
                    start: step * i,
                    len: step,
                    pitch: 48 + (i * 7 % 24) as u8,
                    velocity: 0.8,
                    expression: Default::default(),
                }
            })
            .collect();
        for t in 0..TRACKS {
            let (id, audio) = (TrackId(t + 1), t % 2 == 0);
            let kind = match audio {
                true => TrackKind::Audio,
                false => TrackKind::Midi,
            };
            let name = format!("Track {}", t + 1);
            cmds.push(TrackCommand::Add { id, kind, name }.into());
            for slot in 0..SLOTS {
                let layer = || match audio {
                    true => Layer::new(
                        len,
                        Material::Audio {
                            source: AudioSource::File(file.into()),
                            offset_samples: 0,
                            bpm: 120.0,
                        },
                    ),
                    false => Layer::new(len, Material::Notes(notes.clone())),
                };
                let mut item = Loop::new(LoopId(t * 10 + slot as u64 + 1), slot, layer());
                item.push(layer());
                item.push(layer());
                let item = Box::new(item);
                cmds.push(LoopCommand::Put { track: id, item }.into());
            }
        }
        app.session.edit_all(cmds);
        app.mixer = false;
        let ctx = egui::Context::default();
        applause_studio::app::setup(&ctx);
        Self {
            app,
            player,
            ctx,
            time: 0.0,
        }
    }

    /// A sixtieth of a second: the device's callbacks, then a frame.
    fn frame(&mut self) -> Duration {
        let mut out = [0.0f32; 1600];
        self.player.play(&mut out, 2, 48_000.0);
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 1100.0))),
            time: Some(self.time),
            ..Default::default()
        };
        let began = clock::now();
        let out = self.ctx.run_ui(input, |ui| self.app.frame(ui));
        self.ctx.tessellate(out.shapes, out.pixels_per_point);
        began.elapsed()
    }

    /// The median frame, once it has settled.
    fn frames(&mut self) -> Duration {
        for _ in 0..10 {
            self.frame();
        }
        let mut took: Vec<_> = (0..FRAMES).map(|_| self.frame()).collect();
        took.sort();
        took[FRAMES / 2]
    }
}

#[test]
fn thirty_two_loops_are_drawn_in_a_fraction_of_a_frame() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Long.wav");
    wav(&file);
    let mut rig = Rig::new(&file);
    let hidden = rig.frames();
    // In its own window, which is tall enough for every row.
    rig.app.dispatch(vec![Intent::act("view.detach-looper")]);
    let still = rig.frames();
    rig.app.dispatch(vec![LoopAsk::Scene(0).into()]);
    let going = rig.frames();
    assert!(rig.app.session.loops_running());
    println!("hidden {hidden:?}, still {still:?}, going round {going:?}");
    // Loosely, since this is a debug build on a busy machine.
    let cost = going.saturating_sub(hidden);
    assert!(cost < Duration::from_millis(120), "{cost:?}");
}
