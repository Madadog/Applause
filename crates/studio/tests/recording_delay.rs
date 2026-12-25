//! **The recording delay, from the window**: measuring it, setting it, and what
//! it is remembered as. What is done with it is tested with the session.

use applause_studio_shared as _;

use std::collections::VecDeque;

use applause_session::{Config, Player};
use applause_studio::app::App;
use egui::vec2;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

const BLOCK: usize = 256;
const LATE: usize = 1_200;

struct Rig {
    h: Harness<'static, App>,
    player: Player,
    /// The sound card's input, a sample at a time.
    input: Box<dyn FnMut(f32)>,
    /// From the output to the input, if there is a cable.
    cable: Option<VecDeque<f32>>,
}

impl Rig {
    fn new(inputs: usize) -> Self {
        let mut app = App::new();
        let cfg = Config {
            max_in_channels: inputs,
            ..*app.session.config()
        };
        let (player, mut line) = app.session.open_device_by_hand(cfg);
        let input = Box::new(move |s| {
            let _ = line.push(s);
        });
        app.perform_own("audio.settings");
        let h = Harness::builder()
            .with_size(vec2(1280.0, 900.0))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
        let mut rig = Self {
            h,
            player,
            input,
            cable: None,
        };
        rig.h.run_steps(4);
        rig
    }

    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds * 48_000.0 / BLOCK as f64) as usize {
            for _ in 0..BLOCK {
                let s = self.cable.as_mut().and_then(VecDeque::pop_front);
                (self.input)(s.unwrap_or(0.0));
            }
            let mut out = [0.0f32; BLOCK * 2];
            self.player.play(&mut out, 2, 48_000.0);
            if let Some(cable) = &mut self.cable {
                cable.extend(out.iter().step_by(2));
            }
            self.h.step();
        }
    }

    fn click(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.h.run_steps(2);
    }

    fn ms(&self) -> f32 {
        let s = &self.h.state().session;
        s.recording_delay() as f32 * 1000.0 / s.sample_rate()
    }
}

#[test]
fn measuring_it_sets_it() {
    let mut rig = Rig::new(1);
    rig.cable = Some(vec![0.0; LATE].into());
    rig.click("Measure");
    let pressed = rig.h.state().status.clone();
    assert!(pressed.contains("Measuring"), "{pressed}");
    assert!(rig.h.query_by_label("Listening…").is_some());
    // What finds out that it is over is a frame.
    assert!(rig.h.state().wants_frames());
    rig.run(1.0);
    let status = rig.h.state().status.clone();
    assert!(status.contains("25.0 ms late"), "{status}");
    assert_eq!(rig.h.state().settings.recording_late_ms, Some(25.0));
    assert_eq!(rig.ms(), 25.0);

    // Back to what the device says, which is nothing for this one.
    rig.click("Auto");
    assert_eq!(rig.h.state().settings.recording_late_ms, None);
    assert_eq!(rig.ms(), 0.0);
}

#[test]
fn with_nothing_plugged_in_it_says_so_and_leaves_things_alone() {
    let mut rig = Rig::new(1);
    rig.click("Measure");
    rig.run(1.0);
    let status = rig.h.state().status.clone();
    assert!(status.contains("not measured"), "{status}");
    assert!(status.contains("cable"), "and what to do: {status}");
    assert_eq!(rig.h.state().settings.recording_late_ms, None);
    assert!(rig.h.query_by_label("Measure").is_some(), "to try again");

    let mut deaf = Rig::new(0);
    deaf.click("Measure");
    assert!(!deaf.h.state().session.measuring_delay(), "no input");
}

#[test]
fn another_project_in_front_goes_by_the_same_figure() {
    let mut rig = Rig::new(1);
    rig.click("Move notes as well");
    assert!(rig.h.state().settings.notes_as_pressed);
    let app = rig.h.state_mut();
    app.set_delay(applause_studio::delay::Ask::Late(Some(10.0)));
    app.perform_own("project.new-tab");
    rig.run(0.1);
    assert_eq!(rig.ms(), 10.0);
}

#[test]
fn what_was_set_for_the_looper_is_kept() {
    let old: applause_studio::settings::Settings =
        serde_json::from_str(r#"{"loop_late_ms": 12.5}"#).expect("an older file");
    assert_eq!(old.recording_late_ms, Some(12.5));
    assert!(!old.notes_as_pressed);
}
