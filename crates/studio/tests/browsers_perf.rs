//! **A folder of five thousand files costs a frame what thirty do** — in the
//! list and in the tiles, standing still and being scrolled.
//!
//! Like `perf.rs`: what is asserted is that the size of the folder does not
//! matter, which is true or false on any machine, and the times are printed:
//! `cargo test -p applause-studio --test browsers_perf -- --nocapture`.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::sync::Arc;
use std::time::Duration;

use applause_session::samples::{Codec, Kind, WavInfo};
use applause_session::thumbs::{Picture, Wave};
use applause_session::{Phrase, PhraseNote, Sound};
use applause_studio::gallery::{Cell, Gallery, Look, View};
use applause_studio::theme;
use applause_time::MusicalTime;
use egui::{pos2, vec2, Id, Rect};

const PANEL: (f32, f32) = (320.0, 900.0);
const FRAMES: usize = 60;

fn wave() -> Arc<Picture> {
    Arc::new(Picture::Wave(Wave {
        columns: (0..256)
            .map(|i| (-(i as f32) / 256.0, i as f32 / 256.0))
            .collect(),
        seconds: 1.0,
        info: WavInfo {
            kind: Kind::Wav,
            codec: Codec::Plain,
            sample_rate: 48_000,
            channels: 2,
            bits: 24,
            float: false,
            frames: 48_000,
            kbits: 0,
        },
    }))
}

fn roll() -> Arc<Picture> {
    let notes = (0..256)
        .map(|i| PhraseNote {
            pitch: 36 + (i % 40) as u8,
            velocity: 0.8,
            start: MusicalTime::BEAT * i / 4,
            len: MusicalTime::BEAT / 4,
            channel: 0,
        })
        .collect();
    Arc::new(Picture::of_phrase(&Phrase::new(notes)))
}

/// The quickest frame of many over `count` things, scrolling as it goes, and
/// the most shapes one had.
fn frames(view: View, count: usize) -> (Duration, usize) {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let pictures = [wave(), roll()];
    let mut gallery = Gallery::default();
    let (mut best, mut most, mut asked) = (Duration::MAX, 0, 0usize);
    for f in 0..FRAMES {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(PANEL.0, PANEL.1))),
            time: Some(f as f64 / 60.0),
            events: vec![
                egui::Event::PointerMoved(pos2(100.0, 400.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -300.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                },
            ],
            ..Default::default()
        };
        asked = 0;
        let from = clock::now();
        let out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let look = Look {
                    view,
                    autoplay: true,
                    now: None,
                    empty: "",
                    verbs: &|_| &[],
                    open: None,
                    steps: false,
                };
                gallery.show(ui, "perf", look, count, &mut |i| {
                    asked += 1;
                    Cell {
                        star: None,
                        id: Id::new(i),
                        name: format!("A sample with a name {i}"),
                        note: "1.0 s".into(),
                        kind: "WAV".into(),
                        more: String::new(),
                        folder: false,
                        is_instrument: false,
                        sound: Some(Sound::Audio(format!("/samples/{i}.wav").into())),
                        drag: None,
                        picture: Some(Arc::clone(&pictures[i % 2])),
                    }
                });
            });
        });
        let shapes = out.shapes.len();
        ctx.tessellate(out.shapes, out.pixels_per_point);
        best = best.min(from.elapsed());
        most = most.max(shapes);
    }
    assert!(asked < 200, "{asked} of {count} were described");
    (best, most)
}

#[test]
fn a_big_folder_costs_a_frame_what_a_small_one_does() {
    for view in [View::Rows, View::Tiles, View::Large] {
        let (small, few) = frames(view, 100);
        let (big, many) = frames(view, 5000);
        println!(
            "{}: {big:.2?} a frame for 5,000 files, {small:.2?} for 100; {many} shapes",
            view.name()
        );
        assert!(many <= few + 20, "{many} shapes against {few}");
        assert!(
            // Scrolling the big one is always through names not laid out
            // before, and the small one soon runs out of them.
            big < small * 2 + Duration::from_millis(20),
            "{}: {small:?} became {big:?}",
            view.name()
        );
        assert!(big < Duration::from_millis(60), "{big:?} a frame");
    }
}
