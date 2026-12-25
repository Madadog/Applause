//! **Built-ins with a face of their own**, used by hand: the picture is
//! dragged, scrolled and clicked, and the document is looked at.

use applause_studio_shared as _;

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::TransientCommand;
use applause_session::effects::eq::{param, Field as F, Kind};
use applause_session::effects::{
    Chorus, Compressor, Delay, Equalizer, Filter, Flanger, Gate, LowPass, Reverb, Saturator,
    StereoUtil,
};
use applause_session::{Player, PluginKind, Point};
use applause_studio::{app, faces, App};
use egui::{pos2, vec2, Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect};
use egui_kittest::{kittest::Queryable, Harness};

const TUNE: TrackId = TrackId(3);

struct Rig {
    h: Harness<'static, App>,
    player: Player,
    track: TrackId,
    slot: PluginSlot,
    processor: ProcessorId,
}

impl Rig {
    /// The mix, with `id` at the end of the first track's chain and its window
    /// open.
    fn new(id: BuiltinId) -> Self {
        let mut a = App::mix();
        a.mixer = false;
        let track = TrackId(1);
        let processor = a.session.ids().processor();
        let slot = match id.kind() == PluginKind::Instrument {
            true => PluginSlot::Instrument,
            false => PluginSlot::Fx(a.session.document().track(track).unwrap().fx.len()),
        };
        a.session.edit_all([PluginCommand::Insert {
            track,
            slot,
            id: processor,
            plugin: PluginRef::Builtin(id),
        }
        .into()]);
        a.editors.push(processor);
        let cfg = *a.session.config();
        let (player, _) = a.session.open_device_by_hand(cfg);
        let h = Harness::builder()
            .with_size(vec2(1280.0, 800.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
        app::setup(&h.ctx);
        let mut rig = Self {
            h,
            player,
            track,
            slot,
            processor,
        };
        rig.h.run_steps(4);
        rig
    }

    /// What a parameter is set to, if it has been touched.
    fn set(&self, param: u32) -> Option<f64> {
        let doc = self.h.state().session.document();
        let fx = doc.processor(self.processor)?;
        fx.params.iter().find(|(id, _)| *id == param).map(|p| p.1)
    }

    fn touched(&self) -> usize {
        let doc = self.h.state().session.document();
        doc.processor(self.processor).unwrap().params.len()
    }

    fn undo(&mut self) {
        self.act("edit.undo");
    }

    fn act(&mut self, id: &str) {
        self.h
            .state_mut()
            .dispatch(vec![applause_studio::Intent::act(id)]);
        self.h.run_steps(2);
    }

    fn rect(&self, label: &str) -> Rect {
        self.h.get_by_label(label).rect()
    }

    fn to(&mut self, at: Pos2) {
        self.h.event(Event::PointerMoved(at));
        self.h.step();
    }

    fn button(&mut self, at: Pos2, button: PointerButton, pressed: bool) {
        self.h.event(Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: self.h.ctx.input(|i| i.modifiers),
        });
        self.h.step();
    }

    fn click(&mut self, at: Pos2) {
        self.to(at);
        self.button(at, PointerButton::Primary, true);
        self.button(at, PointerButton::Primary, false);
    }

    fn double(&mut self, at: Pos2) {
        self.click(at);
        self.click(at);
        self.h.run_steps(40);
    }

    fn right(&mut self, at: Pos2) {
        self.to(at);
        self.button(at, PointerButton::Secondary, true);
        self.button(at, PointerButton::Secondary, false);
        self.h.run_steps(4);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.to(from);
        self.button(from, PointerButton::Primary, true);
        for k in 1..=10 {
            self.to(from + (to - from) * (k as f32 / 10.0));
        }
        self.button(to, PointerButton::Primary, false);
        self.h.run_steps(2);
    }

    fn scroll(&mut self, at: Pos2, points: f32) {
        self.to(at);
        self.h.event(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, points),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
        });
        self.h.run_steps(30);
    }

    fn run(&mut self, seconds: f32) {
        let mut out = [0.0f32; 1600];
        for _ in 0..(seconds * 60.0) as usize {
            self.player.play(&mut out, 2, 48_000.0);
            self.h.step();
        }
    }

    /// The same with a frame only now and then, for when nothing is looked at
    /// on the way.
    fn wait(&mut self, seconds: f32) {
        let mut out = [0.0f32; 1600];
        for k in 0..(seconds * 60.0) as usize {
            self.player.play(&mut out, 2, 48_000.0);
            if k % 12 == 0 {
                self.h.step();
            }
        }
        self.run(0.1);
    }
}

/// Where `hz` and `db` are on the equalizer's picture.
fn on_curve(rig: &Rig, hz: f32, db: f32) -> Pos2 {
    let r = rig.rect("Equalizer curve");
    let along = (hz / 20.0).log10() / 3.0;
    pos2(
        r.min.x + along * r.width(),
        r.center().y - db / 36.0 * r.height(),
    )
}

#[test]
fn dragging_a_node_moves_its_band_and_is_undone_in_one() {
    let mut rig = Rig::new(BuiltinId::Eq);
    let from = rig.rect("Band 2").center();
    rig.drag(from, on_curve(&rig, 500.0, 6.0));
    let (freq, gain) = (rig.set(param(1, F::Freq)), rig.set(param(1, F::Gain)));
    assert!((freq.unwrap() - 500.0).abs() < 12.0, "{freq:?}");
    assert!((gain.unwrap() - 6.0).abs() < 0.4, "{gain:?}");
    rig.undo();
    assert_eq!(rig.touched(), 0, "one drag is one step back");
}

#[test]
fn double_clicking_puts_a_band_there_and_takes_it_away() {
    let mut rig = Rig::new(BuiltinId::Eq);
    let at = on_curve(&rig, 3_000.0, 9.0);
    rig.double(at);
    assert_eq!(rig.set(param(3, F::On)), Some(1.0));
    assert!((rig.set(param(3, F::Freq)).unwrap() - 3_000.0).abs() < 40.0);
    assert!((rig.set(param(3, F::Gain)).unwrap() - 9.0).abs() < 0.3);
    rig.h.run_steps(30);
    rig.double(at);
    assert_eq!(rig.set(param(3, F::On)), Some(0.0));
    rig.undo();
    assert_eq!(rig.set(param(3, F::On)), Some(1.0));
    rig.undo();
    assert_eq!(rig.touched(), 0);
}

#[test]
fn a_band_at_the_very_bottom_is_a_low_cut() {
    let mut rig = Rig::new(BuiltinId::Eq);
    rig.double(on_curve(&rig, 26.0, -8.0));
    assert_eq!(
        rig.set(param(3, F::Kind)),
        Some(Kind::HighPass as u8 as f64)
    );
}

#[test]
fn the_wheel_over_a_node_is_its_q() {
    let mut rig = Rig::new(BuiltinId::Eq);
    let at = rig.rect("Band 2").center();
    rig.scroll(at, 100.0);
    let q = rig.set(param(1, F::Q)).expect("the wheel does something");
    assert!(q > 0.75, "{q}");
    rig.undo();
    assert_eq!(rig.touched(), 0, "one turn of the wheel is one step back");
}

#[test]
fn delete_takes_away_the_picked_band_and_not_the_track() {
    let mut rig = Rig::new(BuiltinId::Eq);
    let at = rig.rect("Band 2").center();
    rig.click(at);
    rig.h.run_steps(30);
    let clips = rig.h.state().session.document().tracks[0].clips.len();
    rig.h.key_press(egui::Key::Delete);
    rig.h.run_steps(3);
    assert_eq!(rig.set(param(1, F::On)), Some(0.0));
    let doc = rig.h.state().session.document();
    assert_eq!(doc.tracks[0].clips.len(), clips);
}

#[test]
fn the_right_button_has_the_shapes() {
    let mut rig = Rig::new(BuiltinId::Eq);
    let at = rig.rect("Band 2").center();
    rig.right(at);
    rig.h.get_by_label("Notch").click();
    rig.h.run_steps(3);
    assert_eq!(rig.set(param(1, F::Kind)), Some(Kind::Notch as u8 as f64));
}

#[test]
fn holding_alt_over_a_node_asks_for_that_band_alone() {
    let mut rig = Rig::new(BuiltinId::Eq);
    let at = rig.rect("Band 2").center();
    let asked = |rig: &Rig| rig.h.state().session.watch(rig.processor).unwrap().asked();
    rig.to(at);
    rig.h.run_steps(2);
    assert_eq!(asked(&rig), 0);
    rig.h.event(Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: Modifiers::ALT,
    });
    rig.h.input_mut().modifiers = Modifiers::ALT;
    rig.h.run_steps(3);
    assert_eq!(asked(&rig), 2);
    rig.h.input_mut().modifiers = Modifiers::NONE;
    rig.h.run_steps(3);
    assert_eq!(asked(&rig), 0);
}

#[test]
fn a_knob_is_turned_typed_into_and_put_back() {
    let mut rig = Rig::new(BuiltinId::Eq);
    let at = rig.rect("output dB").center();
    rig.drag(at, at - vec2(0.0, 40.0));
    let up = rig.set(Equalizer::OUTPUT).expect("turned");
    assert!(up > 2.0, "{up}");

    rig.right(at);
    rig.h.get_by_label("Type a Value…").click();
    rig.h.run_steps(4);
    rig.h.event(Event::Text("-3.5".into()));
    rig.h.run_steps(2);
    rig.h.key_press(egui::Key::Enter);
    rig.h.run_steps(3);
    assert_eq!(rig.set(Equalizer::OUTPUT), Some(-3.5));

    rig.to(at);
    rig.h.run_steps(40);
    rig.double(at);
    assert_eq!(rig.set(Equalizer::OUTPUT), Some(0.0));
}

#[test]
fn a_knob_can_be_given_a_lane() {
    let mut rig = Rig::new(BuiltinId::Eq);
    let at = rig.rect("output dB").center();
    rig.right(at);
    let lanes = |rig: &Rig| rig.h.state().session.document().tracks[0].lanes.len();
    let before = lanes(&rig);
    rig.h.get_by_label("Automate").click();
    rig.h.run_steps(3);
    assert_eq!(lanes(&rig), before + 1);
}

#[test]
fn the_sliders_are_one_click_away_and_stay() {
    let mut rig = Rig::new(BuiltinId::Eq);
    rig.h.get_by_label("Sliders").click();
    rig.h.run_steps(4);
    assert!(rig.h.query_by_label("Equalizer curve").is_none());
    assert!(rig.h.query_by_label("low freq").is_some(), "the rows");
    let kept = &rig.h.state().settings.faces;
    assert!(kept.shows_sliders(BuiltinId::Eq));
    rig.h.get_by_label("Sliders").click();
    rig.h.run_steps(4);
    assert!(rig.h.query_by_label("Equalizer curve").is_some());
}

#[test]
fn a_preset_that_comes_with_it_is_one_undoable_edit() {
    let mut rig = Rig::new(BuiltinId::Eq);
    rig.h.get_by_label("presets").click();
    rig.h.run_steps(4);
    rig.h.get_by_label("Telephone").click();
    rig.h.run_steps(4);
    assert!(rig.touched() > 5);
    assert!(rig.h.query_by_label("Telephone").is_some(), "it says so");
    rig.undo();
    assert_eq!(rig.touched(), 0);
}

#[test]
fn another_track_is_laid_over_and_room_is_made_for_it() {
    let mut rig = Rig::new(BuiltinId::Eq);
    let id = rig.processor;
    rig.h.state_mut().faces.state(id).eq.beside = Some(TUNE);
    rig.h.state_mut().session.transport(TransientCommand::Play);
    rig.run(3.0);
    let heard = rig.h.state().session.probing().to_vec();
    assert!(heard.contains(&Point::Output(TUNE)), "{heard:?}");
    let tab = rig.h.query_all_by_label_contains("Make room at").next();
    let at = tab.expect("they collide somewhere").rect().center();
    rig.click(at);
    rig.h.run_steps(3);
    assert_eq!(rig.set(param(3, F::On)), Some(1.0));
    assert_eq!(rig.set(param(3, F::Range)), Some(-6.0));
    let doc = rig.h.state().session.document();
    assert_eq!(doc.processor(id).unwrap().sidechain, Some(TUNE));
}

#[test]
fn the_gate_goes_to_its_sliders_and_back_while_it_is_heard() {
    // It once divided by how many moments of its history fit, which is none
    // for the frame its picture comes back in.
    for id in [BuiltinId::Gate, BuiltinId::Compressor] {
        let mut rig = Rig::new(id);
        rig.run(0.3);
        for _ in 0..3 {
            rig.h.get_by_label("Sliders").click();
            rig.run(0.1);
            rig.h.get_by_label("Sliders").click();
            rig.run(0.1);
        }
        assert!(rig.h.query_by_label("range handle").is_some() || id != BuiltinId::Gate);
    }
}

#[test]
fn the_gate_is_drawn_however_narrow_its_window_is() {
    for id in [BuiltinId::Gate, BuiltinId::Compressor] {
        let mut rig = Rig::new(id);
        for wide in [600.0, 300.0, 200.0, 120.0, 60.0, 1.0] {
            rig.h.set_size(vec2(wide, 800.0));
            rig.run(0.05);
        }
    }
}

#[test]
fn the_threshold_is_dragged_along_the_curve_and_the_ratio_at_its_end() {
    let mut rig = Rig::new(BuiltinId::Compressor);
    let at = rig.rect("threshold handle").center();
    rig.drag(at, at - vec2(60.0, -40.0));
    let down = rig.set(Compressor::THRESHOLD).expect("dragged");
    assert!((-40.0..-30.0).contains(&down), "{down}");
    assert!(rig.rect("threshold handle").center().x < at.x - 50.0);
    let at = rig.rect("ratio handle").center();
    rig.drag(at, at + vec2(0.0, 20.0));
    let ratio = rig.set(Compressor::RATIO).expect("dragged");
    assert!(ratio > 4.5, "{ratio}");
    rig.undo();
    rig.undo();
    assert_eq!(rig.touched(), 0);
}

#[test]
fn the_wheel_over_the_curve_is_the_knee() {
    let mut rig = Rig::new(BuiltinId::Compressor);
    let at = rig.rect("ratio handle").center() - vec2(60.0, -60.0);
    rig.scroll(at, 200.0);
    let knee = rig.set(Compressor::KNEE).expect("the wheel does something");
    assert!((3.0..6.0).contains(&knee), "{knee}");
}

#[test]
fn a_switch_is_thrown_and_a_detector_is_listened_to() {
    let mut rig = Rig::new(BuiltinId::Gate);
    let at = rig.rect("listen to key").center();
    rig.click(at);
    rig.h.run_steps(2);
    assert_eq!(rig.set(Gate::LISTEN), Some(1.0));
    rig.click(at);
    rig.h.run_steps(2);
    assert_eq!(rig.set(Gate::LISTEN), Some(0.0));
}

#[test]
fn an_echo_is_dragged_along_and_the_next_one_down() {
    let mut rig = Rig::new(BuiltinId::Delay);
    let at = rig.rect("echo time").center();
    rig.drag(at, at + vec2(30.0, 0.0));
    let time = rig.set(Delay::TIME).expect("dragged");
    assert!((0.33..0.5).contains(&time), "{time}");
    let at = rig.rect("feedback handle").center();
    rig.drag(at, at - vec2(0.0, 12.0));
    let feedback = rig.set(Delay::FEEDBACK).expect("dragged");
    assert!((0.4..0.8).contains(&feedback), "{feedback}");
    rig.undo();
    rig.undo();
    assert_eq!(rig.touched(), 0);
}

#[test]
fn an_echo_in_time_goes_from_one_length_to_the_next() {
    let mut rig = Rig::new(BuiltinId::Delay);
    let at = rig.rect("sync").center();
    rig.click(at);
    rig.h.run_steps(4);
    let at = rig.rect("echo time").center();
    let now = rig.h.get_by_label("The echoes").rect().min.x + 14.0;
    rig.drag(at, pos2(now + (at.x - now) * 2.05, at.y));
    assert_eq!(
        rig.set(Delay::DIVISION),
        Some(8.0),
        "from an eighth to a quarter"
    );
}

#[test]
fn a_tail_is_dragged_longer_and_its_top_shorter() {
    let mut rig = Rig::new(BuiltinId::Reverb);
    let room = rig.rect("decay handle").center();
    rig.drag(room, room + vec2(40.0, 0.0));
    let set = rig
        .set(Reverb::ROOM)
        .expect("the old one has only its room");
    assert!(set > 0.72, "{set}");
    let hall = rig.rect("mode: Hall").center();
    rig.click(hall);
    rig.h.run_steps(3);
    assert_eq!(rig.set(Reverb::MODE), Some(2.0));
    let at = rig.rect("decay handle").center();
    rig.drag(at, at + vec2(60.0, 0.0));
    let decay = rig.set(Reverb::DECAY).expect("dragged");
    assert!((2.2..4.0).contains(&decay), "{decay}");
    let at = rig.rect("top handle").center();
    rig.drag(at, at - vec2(60.0, 0.0));
    let damp = rig.set(Reverb::DAMP).expect("dragged");
    assert!(damp > 0.45, "{damp}");
    for _ in 0..4 {
        rig.undo();
    }
    assert_eq!(rig.touched(), 0);
}

#[test]
fn the_bend_is_dragged_in_for_more_drive_and_the_bottom_is_spared() {
    let mut rig = Rig::new(BuiltinId::Saturator);
    let knee = rig.rect("drive handle").center();
    rig.drag(knee, knee - vec2(30.0, 0.0));
    let drive = rig.set(Saturator::DRIVE).expect("dragged");
    assert!((3.0..10.0).contains(&drive), "{drive}");
    let line = rig.rect("only above handle").center();
    rig.drag(line, line + vec2(120.0, 0.0));
    let above = rig.set(Saturator::ABOVE).expect("dragged");
    assert!((60.0..400.0).contains(&above), "{above}");
    let clip = rig.rect("curve: Clip").center();
    rig.click(clip);
    rig.h.run_steps(2);
    assert_eq!(rig.set(Saturator::CURVE), Some(3.0));
    for _ in 0..3 {
        rig.undo();
    }
    assert_eq!(rig.touched(), 0);
}

#[test]
fn a_filter_is_dragged_by_its_node_along_and_up() {
    let mut rig = Rig::new(BuiltinId::Filter);
    let node = rig.rect("filter node").center();
    rig.drag(node, node + vec2(120.0, 0.0));
    let hz = rig.set(Filter::CUTOFF).expect("dragged");
    assert!((2_000.0..6_000.0).contains(&hz), "{hz}");
    assert_eq!(rig.set(Filter::Q), None, "only along");
    let node = rig.rect("filter node").center();
    rig.drag(node, node - vec2(0.0, 40.0));
    let q = rig.set(Filter::Q).expect("dragged up");
    assert!((2.0..8.0).contains(&q), "{q}");
    let peak = rig.rect("mode: Peak").center();
    rig.click(peak);
    rig.h.run_steps(2);
    let node = rig.rect("filter node").center();
    rig.drag(node, node + vec2(0.0, 30.0));
    let gain = rig.set(Filter::GAIN).expect("a peak has a gain");
    assert!((-14.0..-4.0).contains(&gain), "{gain}");
    for _ in 0..4 {
        rig.undo();
    }
    assert_eq!(rig.touched(), 0);
}

#[test]
fn the_plain_low_pass_has_the_same_node() {
    let mut rig = Rig::new(BuiltinId::LowPass);
    let node = rig.rect("filter node").center();
    rig.drag(node, node - vec2(100.0, 0.0));
    let hz = rig.set(LowPass::CUTOFF).expect("dragged");
    assert!((200.0..1_500.0).contains(&hz), "{hz}");
}

#[test]
fn the_band_the_voices_move_in_is_dragged_by_its_edges() {
    let mut rig = Rig::new(BuiltinId::Chorus);
    let top = rig.rect("depth handle").center();
    rig.drag(top, top - vec2(0.0, 25.0));
    let depth = rig.set(Chorus::DEPTH).expect("dragged");
    assert!((5.0..10.0).contains(&depth), "{depth}");
    let foot = rig.rect("delay handle").center();
    rig.drag(foot, foot + vec2(0.0, 25.0));
    let time = rig.set(Chorus::TIME).expect("dragged");
    assert!((4.0..11.0).contains(&time), "{time}");
    assert_eq!(rig.set(Chorus::DEPTH), Some(depth), "as wide as it was");
    rig.undo();
    rig.undo();
    assert_eq!(rig.touched(), 0);
    let mut rig = Rig::new(BuiltinId::Flanger);
    let top = rig.rect("depth handle").center();
    rig.drag(top, top + vec2(0.0, 25.0));
    assert!(rig.set(Flanger::DEPTH).is_some_and(|d| d < 2.8));
}

#[test]
fn the_rays_are_dragged_wider_and_narrower() {
    let mut rig = Rig::new(BuiltinId::StereoUtil);
    let ray = rig.rect("width handle").center();
    rig.drag(ray, ray + vec2(0.0, 30.0));
    let wide = rig.set(StereoUtil::WIDTH).expect("dragged");
    assert!((1.3..2.0).contains(&wide), "{wide}");
    let ray = rig.rect("width handle").center();
    rig.drag(ray, ray - vec2(70.0, 0.0));
    assert!(rig.set(StereoUtil::WIDTH).is_some_and(|w| w < 0.9));
    let flip = rig.rect("flip left").center();
    rig.click(flip);
    rig.h.run_steps(2);
    assert_eq!(rig.set(StereoUtil::FLIP_L), Some(1.0));
    for _ in 0..3 {
        rig.undo();
    }
    assert_eq!(rig.touched(), 0);
}

#[test]
fn every_face_comes_to_rest_after_the_sound_does() {
    for id in BuiltinId::ALL {
        let mut rig = Rig::new(id);
        if id == BuiltinId::Filter {
            let sweep = PluginCommand::SetParam {
                track: rig.track,
                slot: rig.slot,
                param: Filter::SWEEP,
                value: 2.0,
            };
            rig.h.state_mut().session.edit_all([sweep.into()]);
        }
        rig.h.state_mut().session.transport(TransientCommand::Play);
        rig.wait(0.5);
        assert!(rig.h.state().faces.moving(), "{id:?}");
        rig.h.state_mut().session.transport(TransientCommand::Stop);
        rig.wait(12.0);
        assert!(!rig.h.state().faces.moving(), "{id:?} is still drawing");
    }
}

#[test]
fn nothing_is_asked_for_when_nothing_moves() {
    let mut rig = Rig::new(BuiltinId::Eq);
    rig.h.state_mut().session.transport(TransientCommand::Play);
    rig.run(0.5);
    assert!(rig.h.state().faces.moving(), "sound is running through it");
    rig.h.state_mut().session.transport(TransientCommand::Stop);
    rig.run(8.0);
    assert!(!rig.h.state().faces.moving(), "at rest, and still drawing");
    let watch = |rig: &Rig| rig.h.state().session.watch(rig.processor).unwrap().on();
    assert!(watch(&rig));
    rig.h.state_mut().editors.clear();
    rig.run(0.1);
    assert!(!watch(&rig), "closed, and still being told");
    let _ = (rig.track, rig.slot, faces::place(&rig.h.ctx, rig.processor));
}

#[test]
fn a_knob_being_dragged_glides_and_a_preset_lands() {
    // Two of the same song, one under the pointer and one that is told.
    let [mut hand, mut told] = [0, 1].map(|_| Rig::new(BuiltinId::Gain));
    for rig in [&mut hand, &mut told] {
        rig.act("transport.play");
        rig.run(2.0);
    }
    let next = |rig: &mut Rig| {
        let mut out = vec![0.0f32; 512];
        rig.player.play(&mut out, 2, 48_000.0);
        out
    };
    let heard = next(&mut hand);
    assert!(heard.iter().any(|x| x.abs() > 0.01), "it plays");
    assert!(heard == next(&mut told));

    let at = hand.rect("gain dB").center();
    hand.to(at);
    hand.button(at, PointerButton::Primary, true);
    for k in 1..4 {
        hand.to(at - vec2(0.0, 12.0 * k as f32));
    }
    let db = hand.set(0).expect("the drag has moved it");
    let set = PluginCommand::SetParam {
        track: told.track,
        slot: told.slot,
        param: 0,
        value: db,
    };
    told.h.state_mut().session.edit(set);
    let apart = |hand: &mut Rig, told: &mut Rig| {
        let (a, b) = (next(hand), next(told));
        a.iter()
            .zip(&b)
            .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()))
    };
    let first = apart(&mut hand, &mut told);
    assert!(first > 0.01, "one is on its way: {first}");
    for _ in 0..60 {
        apart(&mut hand, &mut told);
    }
    // Not to the last bit: the song's reverb still has the glide in it.
    let last = apart(&mut hand, &mut told);
    assert!(
        last < first * 0.05,
        "to where the other is: {last} of {first}"
    );
}
