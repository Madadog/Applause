//! **The looper's panel**, worked as a person works it: with the pointer, the
//! keys and a foot switch, while it plays into nothing.

use applause_studio_shared as _;

use applause_edit::action::Edit;
use applause_edit::{Focus, Selection};
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, TrackId};
use applause_model::looper::{LaunchOn, Loop, LooperPrefs};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{PrefsCommand, TransientCommand};
use applause_session::{DeckState, LoopAsk, Player, RawMidi};
use applause_studio::arrange::{top_h, HEADER_W};
use applause_studio::looper::{Ask, Does, Pad, Press};
use applause_studio::sidebar::{Dragged, FileKind};
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2, Modifiers, Pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;

const VOX: TrackId = TrackId(1);
const KEYS: TrackId = TrackId(2);
/// What the screen shows in a block of sound: 100 frames a second.
const BLOCK: usize = 480;

struct Rig {
    h: Harness<'static, App>,
    player: Player,
    /// The microphone, a sample at a time.
    input: Box<dyn FnMut(f32)>,
}

impl Rig {
    /// An audio track and a synth with a bar of notes on the timeline, at 120,
    /// and the looper open.
    fn new() -> Self {
        let mut app = App::new();
        let s = &mut app.session;
        let cfg = applause_session::Config {
            max_in_channels: 1,
            ..*s.config()
        };
        let (player, mut line) = s.open_device_by_hand(cfg);
        let input = Box::new(move |s| {
            let _ = line.push(s);
        });
        s.set_inputs(vec![0]);
        let add = |id, kind, name: &str| TrackCommand::Add {
            id,
            kind,
            name: name.into(),
        };
        s.edit(add(VOX, TrackKind::Audio, "Vox"));
        s.edit(add(KEYS, TrackKind::Midi, "Keys"));
        let clip = ClipCommand::AddMidi {
            track: KEYS,
            clip: ClipId(90),
            start: MusicalTime::BEAT * 8,
            len: MusicalTime::BEAT * 4,
        };
        s.edit(clip);
        app.mixer = false;
        let h = Harness::builder()
            .with_size(vec2(1280.0, 800.0))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
        let mut rig = Self { h, player, input };
        rig.act("view.toggle-looper");
        rig.quiet(0.05);
        rig
    }

    fn app(&mut self) -> &mut App {
        self.h.state_mut()
    }

    fn act(&mut self, id: &str) {
        self.app().dispatch(vec![Intent::act(id)]);
        self.h.run_steps(2);
    }

    /// Let it play with this at the microphone.
    fn run(&mut self, seconds: f64, level: f32) {
        for _ in 0..(seconds * 48_000.0 / BLOCK as f64).round() as usize {
            for _ in 0..BLOCK {
                (self.input)(level);
            }
            let mut out = [0.0f32; BLOCK * 2];
            self.player.play(&mut out, 2, 48_000.0);
            self.h.step();
        }
    }

    fn quiet(&mut self, seconds: f64) {
        self.run(seconds, 0.0);
    }

    /// Where a slot is drawn, whatever is in it.
    fn slot(&self, track: &str, slot: usize) -> Pos2 {
        let name = format!("Slot {slot} of {track}:");
        self.h.get_by_label_contains(&name).rect().center()
    }

    fn says(&self, track: &str, slot: usize) -> String {
        let name = format!("Slot {slot} of {track}: ");
        let node = self.h.get_by_label_contains(&name);
        let label = node.accesskit_node().label().unwrap_or_default();
        label[name.len()..].to_string()
    }

    fn click(&mut self, at: Pos2) {
        self.h.hover_at(at);
        self.h.step();
        self.h.drag_at(at);
        self.h.step();
        self.h.drop_at(at);
        self.h.step();
    }

    fn drag(&mut self, from: Pos2, to: Pos2, with: Modifiers) {
        self.h.hover_at(from);
        self.h.step();
        self.h.input_mut().modifiers = with;
        self.h.drag_at(from);
        self.h.step();
        for part in [0.3, 1.0] {
            self.h.hover_at(from + (to - from) * part);
            self.h.step();
        }
        self.h.drop_at(to);
        self.h.step();
        self.h.input_mut().modifiers = Modifiers::NONE;
        self.h.step();
    }

    fn state(&self, track: TrackId) -> DeckState {
        self.h.state().session.loop_now(track).state
    }

    fn loops(&self, track: TrackId) -> Vec<Loop> {
        let doc = self.h.state().session.document();
        doc.track(track).unwrap().loops.clone()
    }

    /// A key struck or let go, or a controller moved.
    fn midi(&mut self, data: [u8; 3]) {
        let (frame, len) = (0, 3);
        self.app().session.write_midi(RawMidi { frame, data, len });
    }

    fn select(&mut self, f: impl FnOnce(&mut Selection)) {
        let mut sel = Selection::new();
        f(&mut sel);
        let edit = Edit::Selection(sel);
        self.app().dispatch(vec![Intent::Cursor(vec![edit])]);
        self.h.step();
    }

    /// The clip there is at first, as a loop of KEYS in the first slot.
    fn with_a_loop() -> Self {
        let mut rig = Self::new();
        rig.select(|s| s.select_clip(KEYS, ClipId(90)));
        rig.act("looper.send");
        assert_eq!(rig.loops(KEYS).len(), 1, "{}", rig.h.state().status);
        rig
    }

    fn clips(&self, track: TrackId) -> Vec<(MusicalTime, MusicalTime)> {
        let t = self.h.state().session.document().track(track).unwrap();
        let midi = t.clips.iter().map(|c| (c.start, c.len));
        let audio = t.audio_clips.iter().map(|c| (c.start, c.len));
        midi.chain(audio).collect()
    }

    /// Where the timeline has `beat` on the track so far down.
    fn on_the_timeline(&self, row: usize, beat: f64) -> Pos2 {
        let app = self.h.state();
        let left = 8.0 + applause_studio::sidebar_tabs::RAIL_W + HEADER_W + 8.0;
        let top = 61.0 + top_h(app.sections_lane, app.tempo_lane, app.settings.harmony.lane);
        let y = top + app.view.row_h * (row as f32 + 0.5);
        pos2(left + app.view.x_of(MusicalTime::from_beats(beat)) + 3.0, y)
    }
}

#[test]
fn one_button_records_plays_overdubs_and_plays() {
    let mut rig = Rig::new();
    assert_eq!(rig.says("Vox", 1), "empty");
    let at = rig.slot("Vox", 1);
    rig.app().session.prefer(PrefsCommand::SetLooper {
        looper: LooperPrefs {
            launch: LaunchOn::Beat,
            ..LooperPrefs::default()
        },
    });
    rig.click(at);
    rig.quiet(0.02);
    assert_eq!(rig.state(VOX), DeckState::Recording);
    rig.run(1.9, 0.4);
    assert!(rig.says("Vox", 1).starts_with("recording"));
    rig.click(at);
    rig.quiet(0.02);
    assert!(
        rig.says("Vox", 1).contains("closes in 1 beats"),
        "{}",
        rig.says("Vox", 1)
    );
    rig.quiet(0.3);
    assert_eq!(rig.state(VOX), DeckState::Playing);
    rig.quiet(0.4);
    assert_eq!(rig.says("Vox", 1), "Loop 1, playing");
    let made = rig.loops(VOX);
    assert_eq!((made.len(), made[0].len), (1, MusicalTime::BEAT * 4));
    rig.click(at);
    rig.quiet(0.1);
    assert_eq!(rig.state(VOX), DeckState::Dubbing);
    rig.run(1.0, 0.2);
    rig.click(at);
    rig.quiet(0.6);
    assert_eq!(rig.state(VOX), DeckState::Playing);
    assert_eq!(rig.loops(VOX)[0].layers.len(), 2);
    // The cursor went with the pointer.
    let edit = &rig.h.state().driver.edit;
    assert_eq!((edit.selection.track(), edit.slot), (Some(VOX), 0));
}

#[test]
fn the_keys_work_the_slot_the_cursor_is_on() {
    let mut rig = Rig::with_a_loop();
    rig.select(|s| s.select_track(KEYS));
    let focus = Edit::Focus(Focus::Panel(applause_edit::focus::LOOPER));
    rig.app().dispatch(vec![Intent::Cursor(vec![focus])]);
    rig.h.step();
    rig.h.key_press(egui::Key::Enter);
    rig.quiet(0.1);
    assert_eq!(rig.state(KEYS), DeckState::Playing);
    rig.h.key_press(egui::Key::S);
    rig.quiet(2.1);
    assert_eq!(rig.state(KEYS), DeckState::Idle);
    rig.h.key_press(egui::Key::Num3);
    rig.quiet(0.05);
    assert_eq!(rig.h.state().driver.edit.slot, 2);
    assert!(matches!(
        rig.state(KEYS),
        DeckState::Waiting | DeckState::Recording
    ));
    rig.h.key_press(egui::Key::Delete);
    rig.quiet(0.05);
    assert_eq!(rig.state(KEYS), DeckState::Idle);
}

#[test]
fn a_loop_dragged_to_the_timeline_is_a_clip_there() {
    let mut rig = Rig::with_a_loop();
    let (from, to) = (rig.slot("Keys", 1), rig.on_the_timeline(1, 16.0));
    rig.drag(from, to, Modifiers::NONE);
    let bar = MusicalTime::BEAT * 4;
    assert_eq!(
        rig.clips(KEYS),
        [(bar * 2, bar), (bar * 4, bar)],
        "{}",
        rig.h.state().status
    );
    rig.act("edit.undo");
    assert_eq!(rig.clips(KEYS).len(), 1, "one step");
    assert_eq!(rig.state(KEYS), DeckState::Idle, "a drag is not a click");
    // Audio and notes do not mix.
    let to = rig.on_the_timeline(0, 16.0);
    rig.drag(from, to, Modifiers::NONE);
    assert!(rig.clips(VOX).is_empty());
}

#[test]
fn a_clip_dragged_to_a_slot_is_a_loop_and_stays_where_it_was() {
    let mut rig = Rig::new();
    let clips = rig.clips(KEYS);
    let (from, to) = (rig.on_the_timeline(1, 9.0), rig.slot("Keys", 3));
    rig.drag(from, to, Modifiers::NONE);
    let made = rig.loops(KEYS);
    assert_eq!(made.len(), 1, "{}", rig.h.state().status);
    assert_eq!((made[0].slot, made[0].len), (2, MusicalTime::BEAT * 4));
    assert_eq!(rig.clips(KEYS), clips);
    // Not on a track that plays something else.
    let to = rig.slot("Vox", 1);
    rig.drag(from, to, Modifiers::NONE);
    assert!(rig.loops(VOX).is_empty());
    assert_eq!(rig.clips(KEYS), clips);
}

#[test]
fn a_loop_moves_to_another_slot_and_with_ctrl_is_copied() {
    let mut rig = Rig::with_a_loop();
    let slots = |rig: &Rig| rig.loops(KEYS).iter().map(|l| l.slot).collect::<Vec<_>>();
    rig.drag(rig.slot("Keys", 1), rig.slot("Keys", 2), Modifiers::NONE);
    assert_eq!(slots(&rig), [1]);
    rig.drag(rig.slot("Keys", 2), rig.slot("Keys", 4), Modifiers::COMMAND);
    let mut now = slots(&rig);
    now.sort();
    assert_eq!(now, [1, 3]);
}

/// A little audio file, two seconds long.
fn wav(path: &std::path::Path) {
    let data: Vec<u8> = (0..96_000)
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

#[test]
fn what_the_browser_holds_can_be_dropped_in_a_slot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Beat.wav");
    wav(&path);
    let mut rig = Rig::new();
    // Picked up in the browser, and let go over a slot.
    let carry = |rig: &mut Rig, what: &Dragged, to: Pos2| {
        let from = pos2(700.0, 60.0);
        rig.h.hover_at(from);
        rig.h.step();
        rig.h.drag_at(from);
        rig.h.step();
        egui::DragAndDrop::set_payload(&rig.h.ctx, what.clone());
        rig.h.hover_at(to);
        rig.h.step();
        rig.h.drop_at(to);
        rig.h.run_steps(3);
        egui::DragAndDrop::clear_payload(&rig.h.ctx);
    };
    let kind = FileKind::Audio;
    let to = rig.slot("Vox", 2);
    carry(&mut rig, &Dragged::File { path, kind }, to);
    let made = rig.loops(VOX);
    assert_eq!(made.len(), 1, "{}", rig.h.state().status);
    assert_eq!((made[0].slot, made[0].len), (1, MusicalTime::BEAT * 4));
    assert_eq!(made[0].name.as_deref(), Some("Beat"));
    // One of the library's, written for the track it lands on.
    let what = Dragged::Loop {
        id: "bass/two-beat".into(),
        recipe: None,
        name: "Two-beat".into(),
    };
    let to = rig.slot("Vox", 3);
    carry(&mut rig, &what, to);
    assert_eq!(rig.loops(VOX).len(), 1, "an audio track has no use for it");
    let to = rig.slot("Keys", 1);
    carry(&mut rig, &what, to);
    let made = rig.loops(KEYS);
    assert_eq!(made.len(), 1, "{}", rig.h.state().status);
    assert!(made[0].name.is_some() && made[0].len >= MusicalTime::BEAT * 4);
}

#[test]
fn a_pad_is_taught_by_pressing_it_and_is_not_heard_as_a_note() {
    let mut rig = Rig::with_a_loop();
    rig.midi([0x90, 50, 100]);
    rig.midi([0x80, 50, 0]);
    rig.quiet(0.05);
    let does = Does::Slot(1, 0);
    let teach = Intent::Looper(Ask::Teach(Some(does.clone())));
    rig.app().dispatch(vec![teach]);
    rig.quiet(0.05);
    assert!(
        rig.h.state().looper.teaching.is_some(),
        "what came before does not count"
    );
    rig.midi([0xB0, 64, 127]);
    rig.quiet(0.05);
    let press = Press::Cc(64);
    assert_eq!(rig.h.state().settings.loop_pads, [Pad { press, does }]);
    assert_eq!(
        rig.state(KEYS),
        DeckState::Idle,
        "teaching it is not using it"
    );
    rig.midi([0xB0, 64, 0]);
    rig.midi([0xB0, 64, 127]);
    rig.quiet(0.05);
    assert_eq!(rig.state(KEYS), DeckState::Playing);
    // A song without that track says so.
    let does = Does::Slot(7, 0);
    rig.app().settings.loop_pads.push(Pad {
        press: Press::Note(36),
        does,
    });
    rig.quiet(0.05);
    rig.midi([0x90, 36, 100]);
    rig.quiet(0.05);
    assert!(
        rig.h.state().status.contains("track 8"),
        "{}",
        rig.h.state().status
    );
}

#[test]
fn nothing_is_drawn_again_until_something_moves() {
    let mut rig = Rig::with_a_loop();
    rig.app().watched = true;
    assert!(!rig.h.state().wants_frames(), "open and still");
    let (track, slot) = (KEYS, 0);
    rig.app()
        .dispatch(vec![LoopAsk::Press { track, slot }.into()]);
    rig.quiet(0.1);
    assert!(rig.h.state().wants_frames(), "going round");
    rig.act("view.toggle-looper");
    rig.quiet(0.1);
    assert_eq!(rig.state(KEYS), DeckState::Playing, "hidden is not stopped");
    assert!(!rig.h.state().wants_frames(), "and not to be seen");
}

#[test]
fn the_panel_has_a_window_of_its_own() {
    let mut rig = Rig::with_a_loop();
    rig.act("view.detach-looper");
    assert!(rig.h.state().looper.detached);
    rig.h.get_by_label("Dock").click();
    rig.h.run_steps(2);
    assert!(!rig.h.state().looper.detached && rig.h.state().looper.open);
    rig.act("view.toggle-looper");
    rig.act("view.detach-looper");
    assert!(
        rig.h.state().looper.open,
        "to pop it out is to want to see it"
    );
}

#[test]
fn a_slots_menu_puts_laps_on_the_timeline_and_turns_layers_off() {
    let mut rig = Rig::with_a_loop();
    rig.app().session.transport(TransientCommand::Locate {
        at: MusicalTime::BEAT * 16,
    });
    rig.h.step();
    rig.h
        .get_by_label_contains("Slot 1 of Keys:")
        .click_secondary();
    rig.h.run_steps(2);
    rig.h.get_by_label("x4").click();
    rig.h.run_steps(2);
    let all: i64 = rig.clips(KEYS).iter().map(|c| c.1 .0).sum();
    assert_eq!(all, MusicalTime::BEAT.0 * 4 * 5, "the one, and four laps");
}

#[test]
fn another_project_in_front_stops_the_loops_of_this_one() {
    let mut rig = Rig::with_a_loop();
    let first = rig.h.state().front();
    let (track, slot) = (KEYS, 0);
    rig.app()
        .dispatch(vec![LoopAsk::Press { track, slot }.into()]);
    rig.quiet(0.1);
    assert_eq!(rig.state(KEYS), DeckState::Playing);
    rig.app().new_tab();
    rig.quiet(0.2);
    assert!(!rig.h.state().session.loops_running());
    rig.app().switch_to(first);
    rig.quiet(0.1);
    assert_eq!(rig.loops(KEYS).len(), 1);
    rig.app()
        .dispatch(vec![LoopAsk::Press { track, slot }.into()]);
    rig.quiet(0.1);
    assert_eq!(
        rig.state(KEYS),
        DeckState::Playing,
        "and it can be played again"
    );
}

#[test]
fn a_loop_is_named_in_its_menu_in_one_step() {
    let mut rig = Rig::with_a_loop();
    let slot = rig.h.get_by_label_contains("Slot 1 of Keys:");
    slot.click_secondary();
    rig.h.run_steps(2);
    let field = rig.h.get_by_role(egui::accesskit::Role::TextInput);
    field.focus();
    rig.h.run_steps(2);
    for letter in ["R", "i", "f", "f"] {
        rig.h.event(egui::Event::Text(letter.into()));
        rig.h.run_steps(2);
    }
    assert_eq!(rig.loops(KEYS)[0].name.as_deref(), Some("Riff"));
    rig.app().session.undo();
    assert_eq!(rig.loops(KEYS)[0].name, None);
}

#[test]
fn a_foot_switch_can_be_taught_any_action_and_to_go_to_a_section() {
    use applause_model::ids::MarkerId;
    use applause_model::marker::MarkerCommand;
    let mut rig = Rig::new();
    for (id, name, at) in [(901, "Verse", 0), (902, "Chorus", 8)] {
        let (id, at) = (MarkerId(id), MusicalTime::BEAT * at);
        rig.app().session.edit(MarkerCommand::Add { id, at, name: name.into() });
    }
    let teach = |does| Intent::Looper(Ask::Teach(Some(does)));
    let stay = Does::Action("section.stay".into());
    rig.app().dispatch(vec![teach(stay)]);
    rig.quiet(0.05);
    assert!(rig.h.state().learn_prompt().unwrap().contains("Stay in This Section"));
    rig.midi([0xB0, 64, 127]);
    rig.quiet(0.05);
    rig.app().dispatch(vec![teach(Does::Section(1))]);
    rig.midi([0xB0, 65, 127]);
    rig.quiet(0.05);
    assert!(rig.h.state().status.contains("section 2, Chorus"), "{}", rig.h.state().status);

    rig.act("transport.play-stop");
    rig.quiet(0.1);
    rig.midi([0xB0, 64, 0]);
    rig.midi([0xB0, 64, 127]);
    rig.quiet(0.05);
    assert!(rig.h.state().session.going().is_some_and(|g| g.stays));
    rig.midi([0xB0, 65, 0]);
    rig.midi([0xB0, 65, 127]);
    rig.quiet(0.05);
    let to = rig.h.state().session.going().and_then(|g| g.to);
    assert_eq!(to, Some(MusicalTime::BEAT * 8));
}
