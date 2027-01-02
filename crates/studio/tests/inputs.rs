//! **The inputs of the interface, from the window**: seeing every one of them
//! move, naming them, making a track for one, saying how a track is heard,
//! tuning to one, and keeping what was played before Record was pressed. What
//! the engine and the session make of it is tested with them.

use applause_studio_shared as _;

use applause_model::ids::TrackId;
use applause_model::track::TrackKind;
use applause_session::{Config, Monitoring, Player};
use applause_studio::app::App;
use applause_studio::fixture::Shape;
use applause_studio::Intent;
use egui::vec2;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

const BLOCK: usize = 256;
const WIDE: usize = 8;

struct Rig {
    h: Harness<'static, App>,
    player: Player,
    line: Box<dyn FnMut(f32)>,
    /// What each input carries: how loud, and at what pitch.
    sockets: [(f32, f32); WIDE],
    at: usize,
    wide: usize,
}

impl Rig {
    fn new() -> Self {
        Self::with(App::demo(Shape::demo()))
    }

    fn with(app: App) -> Self {
        Self::sized(app, WIDE, vec2(1280.0, 900.0))
    }

    /// With a device `wide` inputs wide, in a window of this size.
    fn sized(mut app: App, wide: usize, size: egui::Vec2) -> Self {
        let cfg = Config {
            max_in_channels: wide,
            ..*app.session.config()
        };
        let (player, mut line) = app.session.open_device_by_hand(cfg);
        let line = Box::new(move |s| {
            let _ = line.push(s);
        });
        let h = Harness::builder()
            .with_size(size)
            .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
        let mut rig = Self {
            h,
            player,
            line,
            sockets: [(0.0, 110.0); WIDE],
            at: 0,
            wide,
        };
        rig.h.run_steps(3);
        rig
    }

    /// Let the soundcard run for so many blocks, a frame of the window each,
    /// and say what came out of the left speaker.
    fn run(&mut self, blocks: usize) -> Vec<f32> {
        let mut heard = Vec::new();
        for _ in 0..blocks {
            for i in 0..BLOCK {
                let t = (self.at + i) as f32 / 48_000.0 * std::f32::consts::TAU;
                for c in 0..self.wide {
                    let (level, hz) = self.sockets[c % WIDE];
                    (self.line)(level * (t * hz).sin());
                }
            }
            self.at += BLOCK;
            let mut out = [0.0f32; BLOCK * 2];
            self.player.play(&mut out, 2, 48_000.0);
            heard.extend(out.iter().step_by(2));
            self.h.step();
        }
        heard
    }

    fn click(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.run(3);
    }

    fn app(&self) -> &App {
        self.h.state()
    }

    fn audio(&self) -> (TrackId, String) {
        let doc = self.app().session.document();
        let t = doc.tracks.iter().find(|t| t.kind == TrackKind::Audio);
        t.map(|t| (t.id, t.name.clone())).unwrap()
    }

    fn arm(&mut self, track: TrackId) {
        use applause_model::track::TrackCommand;
        self.h
            .state_mut()
            .session
            .edit(TrackCommand::SetArm { id: track, arm: true });
        self.run(2);
    }
}

fn loud(out: &[f32]) -> f32 {
    out.iter().fold(0.0, |m, x| m.max(x.abs()))
}

#[test]
fn every_input_moves_in_the_inputs_window_and_costs_nothing_when_it_is_shut() {
    let mut rig = Rig::new();
    rig.sockets[2].0 = 0.5;
    rig.sockets[6].0 = 1.2;
    rig.run(4);
    assert!(
        !rig.app().session.watching_inputs(),
        "nothing is looking, and the inputs were being measured"
    );

    rig.h.state_mut().perform_own("audio.inputs");
    rig.run(8);
    assert!(rig.app().session.watching_inputs());
    let sockets = &rig.app().sockets;
    assert_eq!(sockets.width(), WIDE);
    let max = |c: u32| sockets.level(c).unwrap().max;
    assert!((max(2) - 0.5).abs() < 0.01, "{}", max(2));
    assert!(max(6) >= 1.0 && sockets.level(6).unwrap().clipped());
    assert_eq!(max(0), 0.0);
    // In words, for somebody who does not read dBFS.
    for said in ["good level", "clipped", "no signal"] {
        assert!(rig.h.query_all_by_label(said).next().is_some(), "{said}");
    }
    assert!(rig.app().wants_frames(), "the meters are moving");

    // Clicking a meter puts its light out; it comes on again if it clips again.
    rig.sockets[6].0 = 0.0;
    rig.run(4);
    rig.click("Level of input 7");
    assert!(!rig.app().sockets.level(6).unwrap().clipped());

    rig.h.state_mut().perform_own("audio.inputs");
    rig.run(4);
    assert!(!rig.app().session.watching_inputs(), "the window is shut");
    // And with nothing coming in, an open window does not keep drawing.
    rig.sockets = [(0.0, 110.0); WIDE];
    rig.h.state_mut().perform_own("audio.inputs");
    rig.run(200);
    assert!(!rig.app().wants_frames(), "silence, and still drawing");
}

#[test]
fn a_socket_is_named_once_and_called_that_wherever_an_input_is_picked() {
    let mut rig = Rig::new();
    let (track, name) = rig.audio();
    rig.h.state_mut().perform_own("audio.inputs");
    rig.run(3);
    rig.h.get_by_label("Name of input 3").click();
    rig.run(2);
    rig.h.get_by_label("Name of input 3").type_text("Kick");
    rig.run(2);
    rig.h.key_press(egui::Key::Enter);
    rig.run(3);
    let names = rig.app().settings.names_of("by hand").to_vec();
    assert_eq!(names, ["", "", "Kick"], "status: {}", rig.app().status);
    rig.h.state_mut().perform_own("audio.inputs");
    rig.run(2);

    rig.click(&format!("Input {name}"));
    rig.click("In 3 Kick");
    assert_eq!(rig.app().session.record_plan().inputs_for(track), [2]);
    assert_eq!(rig.app().inputs().short(track), "3 Kick");

    // Named nothing, it is a number again and the machine keeps nothing.
    assert!(rig.h.state_mut().settings.name_input("by hand", 2, "  "));
    assert!(rig.app().settings.input_names.is_empty());
    // What sockets are called is worked out once a frame, not once a label.
    rig.run(1);
    assert_eq!(rig.app().inputs().short(track), "3");
}

#[test]
fn a_track_for_an_input_is_one_click_and_one_undo() {
    let mut rig = Rig::new();
    let before = rig.app().session.document().tracks.len();
    rig.h.state_mut().perform_own("audio.inputs");
    rig.run(3);
    rig.click("Track for input 5");
    let doc = rig.app().session.document();
    assert_eq!(doc.tracks.len(), before + 1);
    let new = doc.tracks.last().unwrap();
    assert!(new.arm && new.kind == TrackKind::Audio);
    assert_eq!(rig.app().session.record_plan().inputs_for(new.id), [4]);
    assert!(rig.h.query_all_by_label_contains("In 5 (armed)").next().is_some());

    rig.h.state_mut().session.undo();
    rig.run(2);
    assert_eq!(rig.app().session.document().tracks.len(), before);
    assert!(rig.app().session.record_plan().track_inputs.is_empty());
}

#[test]
fn the_strips_chip_says_whether_its_input_is_heard_and_it_is() {
    let mut rig = Rig::new();
    let (track, name) = rig.audio();
    rig.h.state_mut().session.set_inputs(vec![1]);
    // Only this track sounds.
    rig.h.state_mut().dispatch(vec![
        Intent::cursor(applause_edit::action::Edit::Selection({
            let mut s = applause_edit::Selection::new();
            s.select_track(track);
            s
        })),
        Intent::act("track.toggle-solo-selected"),
    ]);
    rig.arm(track);
    rig.sockets[1].0 = 0.5;
    assert!(loud(&rig.run(8)) < 1e-4, "heard, and nobody asked");
    assert!(!rig.app().session.record_plan().monitor, "off out of the box");

    rig.click(&format!("Monitor {name}"));
    let plan = rig.app().session.record_plan();
    assert_eq!(plan.track_monitor.get(&track), Some(&Monitoring::Armed));
    assert!(rig.app().status.contains("by hand"), "{}", rig.app().status);
    assert!(loud(&rig.run(8)) > 0.05, "asked for, and not heard");

    rig.click(&format!("Monitor {name}"));
    assert_eq!(
        rig.app().session.record_plan().monitoring_for(track),
        Monitoring::Off
    );
    rig.run(8);
    assert!(loud(&rig.run(8)) < 1e-4);

    // The other ways, from the chip's own menu.
    rig.h.get_by_label(&format!("Monitor {name}")).click_secondary();
    rig.run(3);
    rig.click("Hear it: always");
    assert_eq!(
        rig.app().session.record_plan().monitoring_for(track),
        Monitoring::Always
    );
    // Always means not armed too: an amp to play through.
    use applause_model::track::TrackCommand;
    rig.h
        .state_mut()
        .session
        .edit(TrackCommand::SetArm { id: track, arm: false });
    rig.run(8);
    assert!(loud(&rig.run(8)) > 0.05, "disarmed, and its amp went quiet");

    // The key walks through the ways, and back to what every track does.
    rig.h.state_mut().perform_own("audio.cycle-monitor");
    assert_eq!(
        rig.app().session.record_plan().monitoring_for(track),
        Monitoring::Off
    );
    rig.h.state_mut().dispatch(vec![Intent::Monitor { track, hear: None }]);
    assert!(rig.app().session.record_plan().track_monitor.is_empty());
}

#[test]
fn selected_tracks_are_dealt_an_input_each() {
    let mut rig = Rig::new();
    for _ in 0..3 {
        rig.h.state_mut().dispatch(vec![Intent::act("track.add-audio")]);
    }
    rig.run(2);
    let audio: Vec<TrackId> = (rig.app().session.document().tracks.iter())
        .filter(|t| t.kind == TrackKind::Audio)
        .map(|t| t.id)
        .collect();
    assert_eq!(audio.len(), 4);
    let mut all = applause_edit::Selection::new();
    for id in &audio {
        all.toggle_track(*id);
    }
    rig.h
        .state_mut()
        .dispatch(vec![Intent::cursor(applause_edit::action::Edit::Selection(all))]);
    // The second of them records a pair, and is given a pair.
    rig.h.state_mut().session.set_track_input(audio[1], Some(vec![0, 1]));
    rig.h.state_mut().deal_inputs(Some(2));
    let plan = rig.app().session.record_plan();
    let got: Vec<_> = audio.iter().map(|t| plan.inputs_for(*t).to_vec()).collect();
    assert_eq!(got, [vec![2], vec![3, 4], vec![5], vec![6]]);

    // More tracks than sockets left: the ones there are, and it says so.
    rig.h.state_mut().deal_inputs(Some(6));
    let plan = rig.app().session.record_plan();
    assert_eq!(plan.inputs_for(audio[0]), [6]);
    assert_eq!(plan.inputs_for(audio[1]), [3, 4], "left as it was");
    assert!(rig.app().status.contains("1 of 4"), "{}", rig.app().status);
}

#[test]
fn what_was_played_before_record_is_kept_from_the_menu() {
    let mut rig = Rig::new();
    let (track, _) = rig.audio();
    let before = rig.app().session.document().track(track).unwrap().audio_clips.clone();
    rig.h.state_mut().session.set_inputs(vec![0]);
    rig.arm(track);
    rig.run(20);
    rig.sockets[0].0 = 0.4;
    rig.run(100);
    rig.sockets[0].0 = 0.0;
    rig.run(20);
    assert!(!rig.app().session.transient().recording);

    rig.h.state_mut().dispatch(vec![Intent::act("transport.keep-played")]);
    rig.run(2);
    let clips = &rig.app().session.document().track(track).unwrap().audio_clips;
    // It is heard, over its own length, wherever it was put.
    let new = |c: &&applause_model::clip::AudioClip| before.iter().all(|b| b.source != c.source);
    assert_eq!(clips.iter().filter(new).count(), 1, "{}", rig.app().status);
    assert!(rig.app().status.starts_with("Kept the last"), "{}", rig.app().status);

    // Asked again with nothing new played, it says so and adds nothing.
    rig.h.state_mut().dispatch(vec![Intent::act("transport.keep-played")]);
    assert!(rig.app().status.contains("Nothing"), "{}", rig.app().status);
}

#[test]
fn the_tuner_names_the_string_on_the_selected_tracks_input() {
    let mut rig = Rig::new();
    let (track, _) = rig.audio();
    rig.h.state_mut().session.set_track_input(track, Some(vec![3]));
    rig.h.state_mut().dispatch(vec![Intent::cursor(
        applause_edit::action::Edit::Selection({
            let mut s = applause_edit::Selection::new();
            s.select_track(track);
            s
        }),
    )]);
    // A low E a fifth of a semitone flat.
    rig.sockets[3] = (0.3, 82.41 * 2f32.powf(-20.0 / 1200.0));
    rig.run(4);
    rig.h.state_mut().perform_own("audio.tuner");
    rig.run(60);
    assert_eq!(rig.app().sockets.tuning, Some(3));
    let tuner = rig.h.get_by_label("Tuner");
    let says = tuner.value().unwrap_or_default();
    assert!(says.starts_with("E2 ") && says.contains("flat"), "{says}");
    assert!(rig.app().wants_frames(), "the needle moves");
    // Not armed, not heard.
    assert!(!rig.app().session.document().track(track).unwrap().arm);

    // Silence, and after a moment it says there is no note.
    rig.sockets[3].0 = 0.0;
    rig.run(400);
    let says = rig.h.get_by_label("Tuner").value().unwrap_or_default();
    assert_eq!(says, "no note");
    rig.h.state_mut().perform_own("audio.tuner");
    rig.run(2);
    assert!(!rig.app().sockets.open);
}

#[test]
fn two_sockets_that_are_not_neighbours_make_a_pair() {
    let mut rig = Rig::new();
    let (track, name) = rig.audio();
    rig.click(&format!("Input {name}"));
    rig.click("Any two as a pair ⏵");
    rig.click("Left: 2 ⏵");
    rig.click("Right: 7");
    assert_eq!(rig.app().session.record_plan().inputs_for(track), [1, 6]);
    assert_eq!(rig.app().inputs().short(track), "2+7");
    assert_eq!(rig.app().status, format!("{name} records from input 2+7"));
    // And it is on the list afterwards, ticked.
    rig.click(&format!("Input {name}"));
    assert!(rig.h.query_by_label("In 2+7").is_some());
}

/// The made-up card of `--inputs`, unplugged while a take is being recorded
/// and plugged in again: the take is kept, the window says what happened, and
/// the card is found again without anybody asking.
#[test]
fn a_card_unplugged_mid_take_keeps_the_take_and_comes_back() {
    let mut app = App::demo(Shape::demo());
    let desk = app.enable_fake_audio(4);
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 900.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.step();
    assert_eq!(h.state().session.device().map(|d| d.input_channels), Some(4));
    let doc = h.state().session.document();
    let track = doc.tracks.iter().find(|t| t.kind == TrackKind::Audio).unwrap().id;
    let before = doc.track(track).unwrap().audio_clips.len() + doc.track(track).unwrap().takes.len();
    desk.say("input 1 -12").unwrap();
    {
        use applause_model::track::TrackCommand;
        use applause_model::TransientCommand as T;
        let s = &mut h.state_mut().session;
        s.edit(TrackCommand::SetArm { id: track, arm: true });
        s.transport(T::Locate { at: applause_time::MusicalTime::from_beats(40.0) });
        s.transport(T::SetRecording { recording: true });
        s.transport(T::Play);
    }
    // The card runs on its own thread, in its own time.
    let wait = |h: &mut Harness<'static, App>, until: &dyn Fn(&App) -> bool, what: &str| {
        for _ in 0..1_500 {
            h.step();
            if until(h.state()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("{what}: {}", h.state().status);
    };
    wait(&mut h, &|a| a.session.transient().playhead.beats() > 41.0, "it never rolled");

    desk.say("device lose").unwrap();
    wait(&mut h, &|a| a.session.lost().is_some(), "nobody noticed the card go");
    let app = h.state();
    assert!(app.session.device().is_none());
    assert!(!app.session.transient().playing);
    assert!(app.status.contains("Made-up card stopped"), "{}", app.status);
    assert!(app.status.contains("on the timeline"), "{}", app.status);
    assert!(app.capture_warning().is_some_and(|w| w.contains("looking for it")));
    assert!(app.wants_frames(), "it has to go on looking");
    let t = app.session.document().track(track).unwrap();
    assert_eq!(t.audio_clips.len() + t.takes.len(), before + 1, "the take went with it");
    let used: Vec<_> = t.audio_clips.iter().chain(&t.takes).map(|c| c.id).collect();
    let next = h.state_mut().session.ids().clip();
    assert!(!used.contains(&next), "{next} is the take's, and was given out again");

    // Looked for and not found, as often as it likes; then it is there.
    for _ in 0..300 {
        h.step();
    }
    assert!(h.state().session.lost().is_some());
    desk.say("device back").unwrap();
    wait(&mut h, &|a| a.session.device().is_some(), "it never came back");
    let app = h.state();
    assert!(app.session.lost().is_none());
    assert!(app.status.starts_with("Made-up card is back"), "{}", app.status);
    assert_eq!(app.session.device().map(|d| d.input_channels), Some(4));
}

/// The windows about inputs on interfaces of every width, in windows of every
/// size: no input at all, one, a pair, eighteen, sixty-four and more than the
/// meters go up to; a window too small for any of it and one far too wide.
#[test]
fn any_number_of_inputs_in_a_window_of_any_size() {
    for wide in [0usize, 1, 2, 18, 64, 80] {
        for size in [vec2(160.0, 120.0), vec2(700.0, 380.0), vec2(2600.0, 500.0)] {
            let mut rig = Rig::sized(App::demo(Shape::demo()), wide, size);
            rig.sockets[0].0 = 0.5;
            rig.sockets[1] = (1.5, 440.0);
            let (track, _) = rig.audio();
            rig.arm(track);
            rig.h.state_mut().perform_own("audio.inputs");
            rig.run(3);
            rig.h.state_mut().perform_own("audio.settings");
            rig.run(3);
            rig.h.state_mut().perform_own("audio.tuner");
            rig.run(6);
            rig.h.state_mut().session.set_track_input(track, Some(vec![70, 3]));
            rig.h.state_mut().deal_inputs(Some(60));
            rig.h.state_mut().keep_played();
            rig.run(3);
            let app = rig.app();
            assert_eq!(app.sockets.width(), wide.min(64), "{wide} inputs at {size:?}");
            assert_eq!(app.session.device().map(|d| d.input_channels), Some(wide));
        }
    }
}


// ---------------------------------------------------------------------------
// Second round: printing, the backend's names, the tuner from a strip, the
// punch on the ruler, the take's clip light, trims.

#[test]
fn a_track_records_what_a_bus_puts_out_from_its_input_menu() {
    use applause_session::Printed;
    let mut rig = Rig::new();
    let (track, name) = rig.audio();
    let bus = {
        let doc = rig.app().session.document();
        let bus = doc.tracks.iter().find(|t| t.kind == TrackKind::Bus).unwrap();
        (bus.id, bus.name.clone())
    };
    rig.click(&format!("Input {name}"));
    rig.click("Record the output of ⏵");
    rig.click(&format!("{} (bus)", bus.1));
    let plan = rig.app().session.record_plan();
    assert_eq!(plan.printed_for(track), Some(Printed::Track(bus.0)));
    assert!(plan.sockets_for(track).is_empty(), "no socket is read for it");
    assert_eq!(rig.app().inputs().short(track), format!("{} out", bus.1));
    assert!(rig.app().status.contains(&format!("{} out", bus.1)), "{}", rig.app().status);
    assert!(rig.app().inputs().describe(track).contains("after its fader"));

    // The whole mix, and back to a socket.
    rig.click(&format!("Input {name}"));
    rig.click(&format!("Record the output of: {} out ⏵", bus.1));
    rig.click("Master (the whole mix)");
    assert_eq!(rig.app().session.record_plan().printed_for(track), Some(Printed::Master));
    assert_eq!(rig.app().inputs().short(track), "Master out");
    rig.click(&format!("Input {name}"));
    rig.click("In 2");
    assert_eq!(rig.app().session.record_plan().printed_for(track), None);
    assert_eq!(rig.app().session.record_plan().inputs_for(track), [1]);
}

#[test]
fn only_the_pairs_an_interface_is_wired_in_are_on_the_list_and_the_rest_behind_any_two() {
    let mut rig = Rig::new();
    let (track, name) = rig.audio();
    rig.click(&format!("Input {name}"));
    assert!(rig.h.query_by_label("In 1–2").is_some());
    assert!(rig.h.query_by_label("In 3–4").is_some());
    assert!(rig.h.query_by_label("In 2–3").is_none(), "half of one pair and half of the next");
    rig.click("Any two as a pair ⏵");
    rig.click("Left: 2 ⏵");
    rig.click("Right: 3");
    assert_eq!(rig.app().session.record_plan().inputs_for(track), [1, 2]);
    // Chosen, it is on the list after all, ticked.
    rig.click(&format!("Input {name}"));
    assert!(rig.h.query_by_label("In 2–3").is_some());
}

#[test]
fn a_socket_is_called_what_the_backend_calls_it_until_somebody_names_it() {
    let mut rig = Rig::new();
    let (track, _) = rig.audio();
    let ports: Vec<String> = ["Card:capture_FL", "Card:capture_FR", "Card:capture_AUX2", "Card:Mic_4"]
        .iter()
        .map(|p| p.to_string())
        .collect();
    rig.h.state_mut().session.device_mut().unwrap().pretend_ports(&ports);
    rig.run(2);
    assert_eq!(rig.app().called, ["Left", "Right", "", "Mic 4"]);
    rig.h.state_mut().session.set_track_input(track, Some(vec![3]));
    assert_eq!(rig.app().inputs().short(track), "4 Mic 4");
    rig.h.state_mut().session.set_track_input(track, Some(vec![2]));
    assert_eq!(rig.app().inputs().short(track), "3", "a number is no name");

    // What is typed wins, and nothing of the backend's is kept as if typed.
    assert!(rig.h.state_mut().settings.name_input("by hand", 3, "Vocal"));
    rig.run(2);
    assert_eq!(rig.app().called, ["Left", "Right", "", "Vocal"]);
    assert_eq!(rig.app().settings.names_of("by hand"), ["", "", "", "Vocal"]);
    assert!(rig.h.state_mut().settings.name_input("by hand", 3, ""));
    rig.run(2);
    assert_eq!(rig.app().called[3], "Mic 4", "and unnamed it is the backend's again");
}

#[test]
fn the_tuner_is_a_click_from_an_armed_strip_and_a_row_in_its_input_menu() {
    let mut rig = Rig::new();
    let (track, name) = rig.audio();
    rig.h.state_mut().session.set_track_input(track, Some(vec![3]));
    rig.run(2);
    assert!(rig.h.query_by_label(&format!("Tune {name}")).is_none(), "not armed: no chip");
    rig.click(&format!("Input {name}"));
    rig.click("Tune (input 4)");
    assert!(rig.app().sockets.open);
    assert_eq!(rig.app().sockets.tuning, Some(3));
    rig.h.state_mut().perform_own("audio.tuner");
    rig.run(2);
    assert!(!rig.app().sockets.open);

    rig.arm(track);
    rig.click(&format!("Tune {name}"));
    assert_eq!(rig.app().sockets.tuning, Some(3), "{}", rig.app().status);
    assert!(!rig.app().session.transient().recording, "nothing is recorded for it");
}

#[test]
fn a_punch_is_the_songs_and_is_said_in_bars_and_beats() {
    use applause_model::transport::TransportCommand;
    use applause_time::MusicalTime;
    let mut rig = Rig::new();
    let beat = MusicalTime::BEAT;
    let entries = rig.app().session.history().depth().0;
    rig.h.state_mut().dispatch(vec![Intent::Command(vec![
        TransportCommand::SetPunch { start: beat * 4, end: beat * 10 }.into(),
    ])]);
    rig.run(2);
    assert_eq!(rig.app().session.document().punch, Some((beat * 4, beat * 10)));
    assert_eq!(rig.app().session.record_plan().punch, Some((beat * 4, beat * 10)), "and the pass goes by it");
    assert_eq!(rig.app().session.history().depth().0, entries + 1);
    assert_eq!(
        applause_studio::punch::stretch(&rig.app().session.document().tempo, (beat * 4, beat * 10)),
        "bar 2 to bar 3 beat 3"
    );
    assert_eq!(rig.h.state_mut().switch("transport.toggle-punch"), Some(true));
    // Saved with it and there again when it is opened.
    let json = serde_json::to_string(rig.app().session.document()).unwrap();
    let back: applause_model::Document = serde_json::from_str(&json).unwrap();
    assert_eq!(back.punch, Some((beat * 4, beat * 10)));
    // Undo takes it away, and the pass with it.
    rig.h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    rig.run(2);
    assert_eq!(rig.app().session.document().punch, None);
    assert_eq!(rig.app().session.record_plan().punch, None);
    // The verb says where, as it is counted.
    rig.h.state_mut().dispatch(vec![
        Intent::Command(vec![TransportCommand::SetLoop { start: beat * 8, end: beat * 16 }.into()]),
        Intent::act("transport.toggle-punch"),
    ]);
    rig.run(2);
    assert!(rig.app().status.contains("bar 3 to bar 5"), "{}", rig.app().status);
}

#[test]
fn an_input_that_clips_during_a_take_lights_the_transport_bar_until_it_is_put_out() {
    let mut rig = Rig::new();
    let (track, name) = rig.audio();
    rig.h.state_mut().session.set_track_input(track, Some(vec![1]));
    rig.arm(track);
    // Hot, and not being recorded: no light.
    rig.sockets[1].0 = 1.4;
    rig.run(12);
    assert!(rig.h.query_by_label("input clipped").is_none(), "nothing is being recorded");
    rig.sockets[1].0 = 0.3;
    rig.run(12);
    rig.h.state_mut().dispatch(vec![Intent::act("transport.record")]);
    rig.run(4);
    rig.h.state_mut().dispatch(vec![Intent::act("transport.play")]);
    rig.run(12);
    assert!(rig.app().session.transient().playing && rig.app().session.transient().recording);
    assert!(rig.h.query_by_label("input clipped").is_none(), "a good level");
    rig.sockets[1].0 = 1.4;
    rig.run(12);
    rig.sockets[1].0 = 0.3;
    rig.run(40);
    assert!(rig.app().status.contains(&name) || rig.h.query_by_label("input clipped").is_some());
    let light = rig.h.get_by_label("input clipped");
    drop(light);
    // It stays on after the pass.
    rig.h.state_mut().dispatch(vec![Intent::act("transport.stop")]);
    rig.run(20);
    assert!(rig.h.query_by_label("input clipped").is_some(), "still lit after the take");
    rig.click("input clipped");
    assert!(rig.h.query_by_label("input clipped").is_none(), "put out by a click");
}

#[test]
fn a_take_that_nothing_came_in_for_is_said_to_be_one() {
    let mut rig = Rig::new();
    let (track, name) = rig.audio();
    rig.h.state_mut().session.set_track_input(track, Some(vec![2]));
    rig.arm(track);
    for (level, silent) in [(0.0, true), (0.02, false)] {
        rig.sockets[2].0 = level;
        // What was there before the take is not in it.
        rig.run(12);
        rig.h.state_mut().dispatch(vec![Intent::act("transport.record")]);
        rig.h.state_mut().dispatch(vec![Intent::act("transport.play")]);
        rig.run(40);
        assert!(!rig.app().status.contains("Nothing was heard"), "not while it may still come");
        rig.h.state_mut().dispatch(vec![Intent::act("transport.stop")]);
        rig.run(4);
        let said = rig.app().status.clone();
        assert_eq!(said.contains(&format!("Nothing was heard on input 3 for {name}")), silent, "{said}");
        rig.h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
        rig.run(2);
    }
}

#[test]
fn a_sockets_trim_is_kept_for_the_interface_and_heard_and_not_recorded_unless_asked() {
    let mut rig = Rig::new();
    let (track, _) = rig.audio();
    rig.h.state_mut().session.set_track_input(track, Some(vec![1]));
    rig.h.state_mut().dispatch(vec![
        Intent::cursor(applause_edit::action::Edit::Selection({
            let mut s = applause_edit::Selection::new();
            s.select_track(track);
            s
        })),
        Intent::act("track.toggle-solo-selected"),
        Intent::Monitor { track, hear: Some(Monitoring::Always) },
    ]);
    rig.sockets[1].0 = 0.2;
    rig.run(12);
    let before = loud(&rig.run(12));
    assert!(before > 0.02, "heard: {before}");
    assert!(rig.h.state_mut().settings.trim_input("by hand", 1, -12.0));
    rig.run(12);
    let after = loud(&rig.run(12));
    let ratio = after / before;
    assert!((ratio - 0.251).abs() < 0.03, "twelve decibels down where it is heard: {ratio}");
    assert_eq!(rig.app().settings.trims_of("by hand"), [0.0, -12.0]);
    assert!(!rig.app().settings.record_trims, "and takes are as they come, out of the box");
    // None is nothing kept.
    assert!(rig.h.state_mut().settings.trim_input("by hand", 1, 0.0));
    assert!(rig.app().settings.input_trims.is_empty());
    rig.run(12);
    let back = loud(&rig.run(12));
    assert!((back / before - 1.0).abs() < 0.05);
}

/// What matters is whether the tracks that are armed have an input, not
/// whether there is one for a track that has not chosen.
#[test]
fn no_input_is_open_is_said_only_of_a_track_that_has_none() {
    let mut rig = Rig::new();
    let (track, _) = rig.audio();
    let warned = |rig: &Rig| rig.app().capture_warning().is_some_and(|w| w.contains("no input"));
    rig.h.state_mut().session.set_inputs(Vec::new());
    rig.arm(track);
    rig.h.state_mut().dispatch(vec![Intent::act("transport.record")]);
    rig.run(2);
    assert!(warned(&rig), "it has none");
    rig.h.state_mut().session.set_track_input(track, Some(vec![1]));
    rig.run(2);
    assert_eq!(rig.app().capture_warning(), None, "it has one of its own");
    // And the other way about.
    let session = &mut rig.h.state_mut().session;
    session.set_inputs(vec![0]);
    session.set_track_input(track, Some(Vec::new()));
    rig.run(2);
    assert!(warned(&rig), "it was given none");
}
