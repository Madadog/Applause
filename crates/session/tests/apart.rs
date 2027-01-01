//! **A plugin in a process of its own, in a project.** It ends, and the project
//! plays on; it is started again, and has what it had.
//!
//! The process is this test program, started again to run [`be_a_process`], and
//! the plugin is one that does as it is told. It can be made nowhere else: in this
//! process there is no such plugin, which is how it shows where one was made.

use applause_session_shared as _;

use std::path::Path;
use std::time::{Duration, Instant};

use applause_engine::Config;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::OutOf;
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_model::TransientCommand;
use applause_plugin::{BuiltinId, NoteEvent, Out, Outs, ParamInfo, Plugin, PluginKind};
use applause_session::apart::{run, Apart, Made, MainHalf, Program};
use applause_session::{GuiTick, HostWindow, Player, Session};
use applause_time::MusicalTime;

const AS_A_PROCESS: &str = "APPLAUSE_TEST_APART";

/// What the plugin does when [`ORDER`] is put to it.
const LEVEL: u32 = 1;
const ORDER: u32 = 2;
const PATCH: f64 = 1.0;
const CRASH: f64 = 2.0;
const HANG: f64 = 3.0;

/// Not a test: what a plugin's process is here.
#[test]
fn be_a_process() {
    let Some(log) = std::env::var_os(AS_A_PROCESS) else {
        return;
    };
    run(&|plugin, _, _, outs| {
        let mut tried = std::fs::OpenOptions::new();
        let tried = tried.create(true).append(true).open(&log);
        std::io::Write::write_all(&mut tried.unwrap(), b".").unwrap();
        if let PluginRef::Vst3 { .. } = plugin {
            let plugin = Box::new(Kit { outs, patch: std::sync::Arc::default() });
            let patch = std::sync::Arc::clone(&plugin.patch);
            let hand = Path::new(&log).with_file_name("hand");
            let main = Some(Box::new(Patch { patch, hand, open: false }) as Box<dyn MainHalf>);
            return Ok(Made { plugin, main });
        }
        let PluginRef::Clap { id, .. } = plugin else {
            panic!("not one of these");
        };
        if id == "broken" {
            std::process::exit(3);
        }
        let patch = std::sync::Arc::default();
        Ok(Made {
            plugin: Box::new(Dc {
                level: 0.0,
                patch: std::sync::Arc::clone(&patch),
            }),
            main: Some(Box::new(Patch {
                patch,
                hand: Path::new(&log).with_file_name("hand"),
                open: false,
            })),
        })
    })
}

/// Plays the same thing for as long as it is there: its level, and a tenth if its
/// patch has been changed.
struct Dc {
    level: f32,
    patch: std::sync::Arc<std::sync::atomic::AtomicU8>,
}

impl Plugin for Dc {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Dc"
    }
    fn prepare(&mut self, _: f32, _: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _: &[NoteEvent]) {
        let patch = self.patch.load(std::sync::atomic::Ordering::Relaxed);
        for s in l.iter_mut().chain(r) {
            *s += self.level + f32::from(patch) * 0.1;
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        let order = ParamInfo::new(ORDER, "Order", 0.0, 9.0, 0.0);
        vec![ParamInfo::new(LEVEL, "Level", 0.0, 1.0, 0.0), order]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            LEVEL => self.level = value,
            ORDER if value == PATCH as f32 => {
                self.patch.store(1, std::sync::atomic::Ordering::Relaxed)
            }
            ORDER if value == CRASH as f32 => std::process::abort(),
            ORDER if value == HANG as f32 => std::thread::sleep(Duration::from_secs(600)),
            _ => {}
        }
    }
}

/// An instrument that plays three things, each the same all the time: a tenth in its first
/// output, and a fifth and two fifths in the two others, or in the first as well for as long
/// as nobody has said that the others are wanted. What is patched is a tenth more.
struct Kit {
    outs: bool,
    patch: std::sync::Arc<std::sync::atomic::AtomicU8>,
}

impl Plugin for Kit {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "Kit"
    }
    fn prepare(&mut self, _: f32, _: usize) {}
    fn outs(&self) -> Vec<Out> {
        [(1, "Snare"), (2, "Toms")].map(|(id, name)| Out { id, name: name.into() }).into()
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        self.process_outs(l, r, notes, &mut Outs::none());
    }
    fn process_outs(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        _: &[NoteEvent],
        outs: &mut Outs<'_>,
    ) {
        let patch = self.patch.load(std::sync::atomic::Ordering::Relaxed);
        let first = 0.1 + f32::from(patch) * 0.1 + if self.outs { 0.0 } else { 0.6 };
        (l.fill(first), r.fill(first));
        for (id, level) in [(1, 0.2), (2, 0.4)] {
            if let Some(place) = outs.place(id).filter(|_| self.outs) {
                outs.at(place).into_iter().for_each(|side| side[..l.len()].fill(level));
            }
        }
    }
}

/// The main thread's half of it.
struct Patch {
    patch: std::sync::Arc<std::sync::atomic::AtomicU8>,
    /// What a hand does in its window, as a file that is there when it does.
    hand: std::path::PathBuf,
    open: bool,
}

impl MainHalf for Patch {
    fn save(&mut self) -> Option<Vec<u8>> {
        let patch = self.patch.load(std::sync::atomic::Ordering::Relaxed);
        Some(vec![b'p', patch])
    }
    fn load(&mut self, chunk: &[u8]) -> bool {
        let [b'p', patch] = chunk else { return false };
        self.patch
            .store(*patch, std::sync::atomic::Ordering::Relaxed);
        true
    }
    fn open_gui(
        &mut self,
        _: Option<HostWindow>,
        _: &str,
        _: &[(u32, f32)],
    ) -> Result<Option<(u32, u32)>, String> {
        self.open = true;
        Ok(None)
    }
    fn gui_visible(&self) -> bool {
        self.open
    }
    fn close_gui(&mut self) {
        self.open = false;
    }
    /// Where its level is, once a preset was loaded: at a quarter.
    fn read_params(
        &mut self,
        params: &mut [ParamInfo],
        _: &dyn Fn(u32) -> bool,
        _: Instant,
    ) -> usize {
        for p in params.iter_mut().filter(|p| p.id == LEVEL) {
            p.value = 0.25;
        }
        params.len()
    }
    fn pump_gui(&mut self) -> GuiTick {
        let Ok(what) = std::fs::read_to_string(&self.hand) else {
            return GuiTick::default();
        };
        std::fs::remove_file(&self.hand).unwrap();
        self.patch.store(1, std::sync::atomic::Ordering::Relaxed);
        GuiTick {
            stale: what == "preset",
            latency: (what == "preset").then_some(100),
            ..GuiTick::default()
        }
    }
}

fn plugin(id: &str) -> PluginRef {
    PluginRef::Clap {
        bundle: "/nowhere/to/be.clap".into(),
        id: id.into(),
    }
}

/// A project on a sound card that is this test.
struct Rig {
    dir: tempfile::TempDir,
    s: Session,
    card: Player,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(Config::default());
        s.set_plugin_program(program(dir.path()));
        s.edit(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Audio,
            name: "one".into(),
        });
        let (card, _) = s.open_device_by_hand(Config::default());
        s.transport(TransientCommand::Play);
        Rig { dir, s, card }
    }

    fn insert(&mut self, at: usize, plugin: PluginRef) {
        self.s.edit(PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Fx(at),
            id: ProcessorId(at as u64 + 1),
            plugin,
        });
    }

    fn set(&mut self, at: usize, param: u32, value: f64) {
        self.s.edit(PluginCommand::SetParam {
            track: TrackId(1),
            slot: PluginSlot::Fx(at),
            param,
            value,
        });
    }

    /// What is heard, once it is the same for a while.
    fn heard(&mut self) -> f32 {
        let mut out = [0.0f32; 512];
        for _ in 0..200 {
            self.card.play(&mut out, 2, 48_000.0);
            self.s.poll();
        }
        // As it went into the pan, which takes three decibels off the middle,
        // to the nearest hundredth.
        (out[510] * std::f32::consts::SQRT_2 * 100.0).round() / 100.0
    }

    /// That this is what is heard, or will be: a card that is this much in a hurry
    /// on a machine that is busy is not answered in time every time.
    fn hears(&mut self, what: f32) {
        let mut last = 0.0;
        let given_up = Instant::now() + Duration::from_secs(20);
        while Instant::now() < given_up {
            last = self.heard();
            if last == what {
                return;
            }
        }
        panic!("{last} is heard, and not {what}");
    }

    fn wait_for(&mut self, what: &str, mut until: impl FnMut(&mut Rig) -> bool) {
        let given_up = Instant::now() + Duration::from_secs(20);
        while !until(self) {
            assert!(Instant::now() < given_up, "{what}");
            self.heard();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn crash(&mut self, at: usize) {
        self.set(at, ORDER, CRASH);
        self.wait_for("it did not crash", |r| !r.s.troubles().is_empty());
    }

    /// Do `what` in the plugin's own window.
    fn by_hand(&mut self, what: &str) {
        let file = self.dir.path().join("hand");
        std::fs::write(&file, what).unwrap();
        self.wait_for("nobody looked", |_| !file.exists());
    }

    /// How many plugins were tried to be made in another process.
    fn tried(&self) -> usize {
        std::fs::read(self.dir.path().join("tried")).map_or(0, |t| t.len())
    }
}

fn program(dir: &Path) -> Program {
    Program {
        path: "/proc/self/exe".into(),
        args: ["be_a_process", "--exact", "--nocapture"]
            .map(Into::into)
            .into(),
        env: vec![(AS_A_PROCESS.into(), dir.join("tried").into())],
    }
}

#[test]
fn no_plugin_runs_apart_until_it_is_asked_for() {
    let mut r = Rig::new();
    r.insert(0, plugin("dc"));
    r.insert(1, PluginRef::Builtin(BuiltinId::Gain));
    assert_eq!(r.tried(), 0);
    assert_eq!(r.s.missing_plugins().len(), 1, "there is none in here");
    let trouble = &r.s.troubles()[0];
    assert!(!trouble.ended && !trouble.restart);
    assert_eq!(r.s.restart_plugin(ProcessorId(1)), 0);
    assert!(!r
        .s
        .set_plugin_apart(&PluginRef::Builtin(BuiltinId::Gain), true));
}

#[test]
fn choosing_it_moves_what_is_running_and_takes_its_patch_along() {
    let mut r = Rig::new();
    r.insert(0, plugin("dc"));
    r.set(0, LEVEL, 0.25);
    assert!(r.s.set_plugin_apart(&plugin("dc"), true));
    assert!(!r.s.set_plugin_apart(&plugin("dc"), true));
    assert_eq!(r.s.troubles(), []);
    r.hears(0.25);
    r.set(0, ORDER, PATCH);
    r.hears(0.35);
    r.set(0, ORDER, 0.0);

    // Here again, where there is no such plugin. The one that plays goes on until
    // there is another, and what it had is not lost.
    assert!(r.s.set_plugin_apart(&plugin("dc"), false));
    assert_eq!(r.s.missing_plugins().len(), 1);
    r.hears(0.35);
    assert!(r.s.set_every_plugin_apart(true));
    r.heard();
    r.set(0, LEVEL, 0.3);
    r.hears(0.4);
    // Chosen as well as one of all: nothing to move.
    let tried = r.tried();
    r.s.set_plugin_apart(&plugin("dc"), true);
    r.s.set_every_plugin_apart(false);
    r.hears(0.4);
    assert_eq!(r.tried(), tried);
}

#[test]
fn the_project_plays_on_when_it_crashes_and_restart_brings_back_every_copy() {
    let mut r = Rig::new();
    r.s.set_every_plugin_apart(true);
    for at in 0..3 {
        r.insert(at, plugin(if at == 2 { "other" } else { "dc" }));
    }
    for (at, level) in [(0, 0.1), (1, 0.2), (2, 0.4)] {
        r.set(at, LEVEL, level);
    }
    r.set(1, ORDER, PATCH);
    r.hears(0.8);
    // What it is known to have, since nobody can ask it later.
    let dir = r.dir.path().join("project");
    std::fs::create_dir(&dir).unwrap();
    r.s.save(&dir).unwrap();

    r.crash(0);
    r.hears(0.4); // the other plugin and nothing else
    let troubles = r.s.troubles();
    let these: Vec<u64> = troubles.iter().map(|t| t.processor.get()).collect();
    assert_eq!(these, [1, 2]);
    assert!(troubles.iter().all(|t| t.ended && t.restart));
    assert!(troubles[0].why.contains("crashed"), "{}", troubles[0].why);
    assert!(r.s.missing_plugins().is_empty(), "it was loaded");

    // An edit does not start it again, and a save has not forgotten it.
    let tried = r.tried();
    r.set(1, LEVEL, 0.3);
    r.set(0, ORDER, 0.0);
    r.s.save(&dir).unwrap();
    assert_eq!(r.tried(), tried);
    let saved = &r.s.document().tracks[0].fx[1];
    assert_eq!(saved.state.as_deref(), Some(&[b'p', 1][..]));

    assert_eq!(r.s.restart_plugin(ProcessorId(1)), 2);
    assert_eq!(r.s.troubles(), []);
    r.hears(0.9); // with the knob as it was turned meanwhile
    assert_eq!(r.s.restart_plugin(ProcessorId(1)), 0, "it is well");
}

#[test]
fn one_that_hangs_is_stopped_and_can_be_started_again() {
    let mut r = Rig::new();
    r.s.set_every_plugin_apart(true);
    r.insert(0, plugin("dc"));
    r.set(0, LEVEL, 0.5);
    r.hears(0.5);
    r.set(0, ORDER, HANG);
    r.wait_for("it was not stopped", |r| !r.s.troubles().is_empty());
    assert!(r.s.troubles()[0].why.contains("answer"));
    r.set(0, ORDER, 0.0);
    r.s.restart_plugin(ProcessorId(1));
    r.hears(0.5);
}

#[test]
fn one_that_cannot_be_made_is_tried_once_however_many_copies_there_are() {
    let mut r = Rig::new();
    r.s.set_every_plugin_apart(true);
    for at in 0..5 {
        r.insert(at, plugin("broken"));
    }
    assert_eq!(r.tried(), 1);
    let troubles = r.s.troubles();
    assert_eq!(troubles.len(), 5);
    assert!(
        troubles.iter().all(|t| t.restart && !t.ended),
        "{troubles:?}"
    );
    assert_eq!(r.s.restart_plugin(ProcessorId(3)), 0);
    assert_eq!(r.tried(), 2);
}

#[test]
fn a_bounce_and_a_change_of_rate_have_it_in_them() {
    let mut r = Rig::new();
    r.s.set_every_plugin_apart(true);
    r.insert(0, plugin("dc"));
    r.set(0, LEVEL, 0.5);
    r.set(0, ORDER, PATCH);
    r.hears(0.6);
    let (l, _) = r.s.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
    let last = l[l.len() - 1] * std::f32::consts::SQRT_2;
    assert!((last - 0.6).abs() < 0.01, "{last}");

    // Made anew for the rate, with a patch that is in no document yet.
    r.set(0, ORDER, 0.0);
    let at_96k = Config {
        sample_rate: 96_000.0,
        ..Config::default()
    };
    r.card = r.s.open_device_by_hand(at_96k).0;
    r.hears(0.6);
}

#[test]
fn another_project_runs_them_where_this_one_does() {
    let mut r = Rig::new();
    r.s.set_plugin_apart(&plugin("dc"), true);
    let mut beside = r.s.beside();
    assert!(beside.apart().wants(&plugin("dc")));
    beside.edit(TrackCommand::Add {
        id: TrackId(1),
        kind: TrackKind::Audio,
        name: "one".into(),
    });
    beside.edit(PluginCommand::Insert {
        track: TrackId(1),
        slot: PluginSlot::Fx(0),
        id: ProcessorId(1),
        plugin: plugin("dc"),
    });
    assert_eq!(beside.troubles(), []);
    // Changed here meanwhile, and so there when it has the sound.
    r.s.set_plugin_apart(&plugin("dc"), false);
    assert_eq!(beside.troubles(), []);
    r.s.hand_over(&mut beside);
    assert_eq!(beside.missing_plugins().len(), 1);
}

#[test]
fn what_was_chosen_is_there_the_next_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plugins-apart.json");
    let mut s = Session::new(Config::default());
    s.set_apart(Apart::load(&path));
    s.set_plugin_apart(&plugin("dc"), true);
    let mut s = Session::new(Config::default());
    assert!(!s.apart().wants(&plugin("dc")), "a session keeps to itself");
    s.set_apart(Apart::load(&path));
    assert!(s.apart().wants(&plugin("dc")));
}

/// A knob in the plugin's window that it says nothing of is found at a save, and
/// is no step to undo. What came before it still is, and leaves the knob alone.
#[test]
fn an_undo_leaves_what_was_done_in_the_plugins_window() {
    let mut r = Rig::new();
    r.s.set_plugin_apart(&plugin("dc"), true);
    r.insert(0, plugin("dc"));
    let copy = r.dir.path().join("copy");
    r.s.autosave(&copy).unwrap();
    let rename = |name: &str| TrackCommand::Rename {
        id: TrackId(1),
        name: name.into(),
    };
    r.s.edit(rename("two"));
    r.by_hand("knob");
    r.hears(0.1);
    r.s.autosave(&copy).unwrap();
    r.s.edit(rename("three"));

    let tried = r.tried();
    r.s.undo();
    r.s.undo();
    assert_eq!(r.s.document().tracks[0].name, "one");
    r.hears(0.1);
    r.s.redo();
    r.hears(0.1);
    assert_eq!(r.tried(), tried, "it plays on, and is not made again");
}

/// And one the document knows of: a preset with another level in it than the
/// one the user had set is not put back to that when the project is opened.
#[test]
fn a_preset_loaded_in_the_plugins_window_is_what_the_document_has_then() {
    let mut r = Rig::new();
    r.s.set_plugin_apart(&plugin("dc"), true);
    r.insert(0, plugin("dc"));
    r.set(0, LEVEL, 0.5);
    r.hears(0.5);
    // Said with no window open it is what a plugin says as it is made.
    r.by_hand("preset");
    for _ in 0..10 {
        let ticks = r.s.pump_plugin_guis();
        assert!(ticks.is_empty(), "{ticks:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
    r.s.open_plugin_gui(ProcessorId(1), None, "dc").unwrap();
    r.by_hand("preset");
    let mut moved = Vec::new();
    r.wait_for("it was not said", |r| {
        let ticks = r.s.pump_plugin_guis();
        moved.extend(ticks.into_iter().flat_map(|(_, t)| t.edits));
        !moved.is_empty()
    });
    assert_eq!(moved, [(LEVEL, 0.25)]);
}

/// A plugin may play all it has into its first output until it is told that the others are
/// wanted, and that has to be said before it is made.
#[test]
fn an_output_of_a_plugin_is_heard_on_a_track_of_its_own() {
    let mut r = Rig::new();
    r.s.set_every_plugin_apart(true);
    let (kit, snare) = (TrackId(5), TrackId(6));
    let id = ProcessorId(50);
    r.s.edit(TrackCommand::Add { id: kit, kind: TrackKind::Midi, name: "kit".into() });
    let plugin = PluginRef::Vst3 { module: "/nowhere/to/be.vst3".into(), uid: "kit".into() };
    r.s.edit(PluginCommand::Insert { track: kit, slot: PluginSlot::Instrument, id, plugin });
    let names: Vec<&str> = r.s.offers()[&id].iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["Snare", "Toms"]);
    r.hears(0.7);
    r.by_hand("patch");
    r.hears(0.8);

    let mut track = Track::new(snare, TrackKind::Bus, "Snare".into());
    track.hears = Some(OutOf { track: kit, out: 1 });
    r.s.edit(TrackCommand::Insert { track: Box::new(track), index: 2 });
    // The toms are in an output that nobody hears, as the plugin has been told to do.
    r.hears(0.4);
    r.s.edit(TrackCommand::SetMute { id: kit, mute: false });
    r.s.edit(TrackCommand::SetGain { id: snare, db: -120.0 });
    r.hears(0.2);
    r.s.edit(TrackCommand::Remove { id: snare });
    r.hears(0.8);

    r.s.edit(TrackCommand::Remove { id: kit });
    assert!(r.s.offers().is_empty());
}
