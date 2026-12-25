//! **Installed plugins in processes of their own, against the same ones here.**
//!
//! A project with one of them in it is bounced both ways, and every bit of the
//! two has to be the same. Then its editor is opened in a window of ours, from the
//! other process: it draws there at the size it has here, moves while it plays, and
//! is closed, opened again, and opened again on the other side when the plugin is
//! moved with its editor open.
//!
//! The plugins are the ones named below that are installed, and the test passes
//! without testing anything where none is. Editors are opened only where
//! `APPLAUSE_QA_DISPLAY` names an X server nobody is looking at. It is one test
//! beside the one that is the other process, because some plugins crash the process
//! they are in as it exits.

#![cfg(all(
    target_os = "linux",
    feature = "clap",
    feature = "lv2",
    feature = "vst3"
))]

use applause_session_shared as _;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use applause_hosts::HostWindow;
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::ClipCommand;
use applause_model::curve::Interp;
use applause_model::ids::{ClipId, LaneId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_plugin::{BuiltinId, ParamInfo};
use applause_session::apart::{made, run, Apart, Program};
use applause_session::{Config, Session};
use applause_time::MusicalTime;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{ConnectionExt as _, CreateWindowAux, ImageFormat, WindowClass};
use x11rb::rust_connection::RustConnection;

const AS_A_PROCESS: &str = "APPLAUSE_TEST_INSTALLED";
const KEYS: TrackId = TrackId(1);
const OTHER: TrackId = TrackId(2);
const PLUGIN: ProcessorId = ProcessorId(7);

/// One of each format: file, id and where it goes. Ones that play the same thing
/// twice, which not all do.
const CLAP: (&str, &str, PluginSlot) = ("Odin2", "com.thewavewarden.odin2", PluginSlot::Instrument);
const VST3: (&str, &str, PluginSlot) = (
    "Valentine",
    "abcdef019182faeb56616c6e56303031",
    PluginSlot::Fx(0),
);
/// Its running half sends its editor a spectrum.
const LV2: (&str, PluginSlot) = ("http://gareus.org/oss/lv2/fil4#stereo", PluginSlot::Fx(0));

/// Not a test: what a plugin's process is here.
#[test]
fn be_a_process() {
    if std::env::var_os(AS_A_PROCESS).is_some() {
        run(&made);
    }
}

/// A tune with a change of tempo in it, the plugin in the middle of it with a
/// parameter on the move, and another track for its side-chain.
fn project(plugin: &PluginRef, slot: PluginSlot, apart: bool) -> Session {
    let mut s = Session::new(Config::default());
    s.set_plugin_program(Program {
        path: "/proc/self/exe".into(),
        args: ["be_a_process", "--exact", "--nocapture"]
            .map(Into::into)
            .into(),
        env: vec![(AS_A_PROCESS.into(), "1".into())],
    });
    let mut asked = Apart::default();
    asked.set_every(apart);
    s.set_apart(asked);
    // All at once: a session that nobody takes a block from holds few edits.
    let mut all: Vec<Command> = Vec::new();
    for (track, pitch) in [(KEYS, 57), (OTHER, 45)] {
        all.push(
            TrackCommand::Add {
                id: track,
                kind: TrackKind::Midi,
                name: "t".into(),
            }
            .into(),
        );
        // The plugin itself, or something for an effect to work on.
        let (id, instrument) = match (track, slot) {
            (KEYS, PluginSlot::Instrument) => (PLUGIN, plugin.clone()),
            _ => (
                ProcessorId(track.0),
                PluginRef::Builtin(BuiltinId::PolySynth),
            ),
        };
        all.push(insert(track, PluginSlot::Instrument, id, instrument));
        let clip = ClipId(track.0);
        let (start, len) = (MusicalTime::ZERO, MusicalTime::BEAT * 8);
        all.push(
            ClipCommand::AddMidi {
                track,
                clip,
                start,
                len,
            }
            .into(),
        );
        all.extend((0..7u8).map(|n| {
            NoteCommand::Add {
                track,
                clip,
                note: NoteId(n.into()),
                pitch: pitch + n * 5 % 12,
                start: MusicalTime::BEAT * n.into(),
                len: MusicalTime::BEAT * 2,
                velocity: 0.4 + f32::from(n) * 0.08,
            }
            .into()
        }));
    }
    let (at, bpm) = (MusicalTime::BEAT * 4, 171.0);
    all.push(TempoCommand::SetSegment { at, bpm }.into());
    if slot != PluginSlot::Instrument {
        let (track, source) = (KEYS, OTHER);
        all.push(insert(track, slot, PLUGIN, plugin.clone()));
        all.push(
            PluginCommand::SetSidechain {
                track,
                slot,
                source,
            }
            .into(),
        );
    }
    s.edit_all(all);
    let knob = (s.params(PLUGIN).iter()).find(|p| !p.stepped && p.max > p.min);
    if let Some(knob) = knob.cloned() {
        s.edit_all(a_sweep(&knob));
    }
    assert!(s.last_error().is_none());
    s
}

fn insert(track: TrackId, slot: PluginSlot, id: ProcessorId, plugin: PluginRef) -> Command {
    PluginCommand::Insert {
        track,
        slot,
        id,
        plugin,
    }
    .into()
}

/// All of `knob`, from one end of the tune to the other.
fn a_sweep(knob: &ParamInfo) -> [Command; 3] {
    let (track, lane) = (KEYS, LaneId(1));
    let len = MusicalTime::BEAT * 8;
    let lane_of_it = AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::PluginParam {
            processor: PLUGIN,
            param: knob.id,
        },
        default: knob.value.into(),
        scale: Some(knob.scale()),
    };
    let point = |at, value: f32| AutomationCommand::SetPoint {
        track,
        lane,
        at,
        value: value.into(),
        interp: Interp::Linear,
        tension: 0.0,
    };
    let (its_start, its_end) = (point(MusicalTime::ZERO, knob.min), point(len, knob.max));
    [lane_of_it.into(), its_start.into(), its_end.into()]
}

/// Every bit of it.
fn bounced(s: &mut Session) -> Vec<u32> {
    let (l, r) = s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 9);
    assert!(l.iter().any(|s| s.abs() > 0.001), "it is silent");
    l.iter().chain(&r).map(|s| s.to_bits()).collect()
}

/// The X server nobody is looking at.
struct Desk {
    x: RustConnection,
    root: u32,
}

impl Desk {
    fn window(&self) -> u32 {
        let id = self.x.generate_id().unwrap();
        let aux = CreateWindowAux::new().override_redirect(1);
        let class = WindowClass::INPUT_OUTPUT;
        (self.x)
            .create_window(0, id, self.root, 0, 0, 900, 700, 0, class, 0, &aux)
            .unwrap();
        self.x.map_window(id).unwrap().check().unwrap();
        id
    }

    /// The window an editor has put into `window`, as wide and as high.
    fn drawn_in(&self, window: u32) -> Option<(u16, u16)> {
        let tree = self.x.query_tree(window).unwrap().reply().unwrap();
        let child = *tree.children.first()?;
        let size = self.x.get_geometry(child).unwrap().reply().unwrap();
        Some((size.width, size.height))
    }

    fn picture(&self, window: u32) -> Vec<u8> {
        let whole = (self.x).get_image(ImageFormat::Z_PIXMAP, window, 0, 0, 900, 700, !0);
        whole.unwrap().reply().unwrap().data
    }
}

/// Its editor, opened in a window of ours. `None` if it has none here.
fn opened(desk: &Desk, s: &mut Session) -> Option<(u32, (u16, u16))> {
    let window = desk.window();
    let host = HostWindow {
        x11: window.into(),
        scale: None,
    };
    if let Err(why) = s.open_plugin_gui(PLUGIN, Some(host), "editor") {
        eprintln!("not opened: {why}");
        return None;
    }
    play(s, 0.5);
    let size = desk.drawn_in(window);
    Some((window, size.expect("the editor put nothing in its window")))
}

/// With its editor pumped, for this many seconds.
fn play(s: &mut Session, seconds: f32) {
    let from = Instant::now();
    while from.elapsed() < Duration::from_secs_f32(seconds) {
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        s.render(&mut l, &mut r);
        s.poll();
        s.pump_plugin_guis();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Whether it looks different once the song has played a little.
fn moves(desk: &Desk, s: &mut Session, window: u32) -> bool {
    let still = desk.picture(window);
    s.transport(TransientCommand::Play);
    play(s, 1.0);
    desk.picture(window) != still
}

fn check_editor(desk: &Desk, plugin: &PluginRef, slot: PluginSlot) {
    let mut s = project(plugin, slot, false);
    let Some((window, here)) = opened(desk, &mut s) else {
        return;
    };
    let moves = self::moves(desk, &mut s, window);
    drop(s);
    let mut s = project(plugin, slot, true);
    let (window, size) = opened(desk, &mut s).expect("it has one here");
    assert_eq!(size, here, "another size");
    assert!(
        self::moves(desk, &mut s, window) || !moves,
        "nothing in it moves"
    );
    s.close_plugin_gui(PLUGIN);
    assert_eq!(desk.drawn_in(window), None, "closed");
    let (window, size) = opened(desk, &mut s).expect("and again");
    assert_eq!(size, here, "the second time");

    // Moved to this process with its editor open, which goes first.
    s.set_every_plugin_apart(false);
    assert_eq!(s.unseated(), [PLUGIN]);
    assert_eq!(desk.drawn_in(window), None, "moved");
    let (window, size) = opened(desk, &mut s).expect("on this side");
    assert_eq!(size, here, "on this side");
    s.set_every_plugin_apart(true);
    assert_eq!(desk.drawn_in(window), None, "and back");
    let (window, _) = opened(desk, &mut s).expect("on the other side");
    assert_eq!(s.troubles(), []);
    drop(s);
    let given_up = Instant::now() + Duration::from_secs(5);
    while desk.drawn_in(window).is_some() {
        assert!(Instant::now() < given_up, "left behind by its project");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn an_installed_plugin_is_the_same_apart() {
    leave_before_plugin_destructors();
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    let (name, id, slot) = CLAP;
    let bundle = home.join(".clap").join(format!("{name}.clap"));
    let there = bundle.exists();
    let id = id.to_string();
    let clap = (there, PluginRef::Clap { bundle, id }, slot);
    let (name, uid, slot) = VST3;
    let module = home.join(".vst3").join(format!("{name}.vst3"));
    let there = module.exists();
    let uid = uid.to_string();
    let vst3 = (there, PluginRef::Vst3 { module, uid }, slot);
    let (uri, slot) = LV2;
    let lv2 = (true, PluginRef::Lv2 { uri: uri.into() }, slot);
    let desk = std::env::var_os("APPLAUSE_QA_DISPLAY").map(|display| {
        // The only test here, and before anything reads them.
        std::env::set_var("DISPLAY", &display);
        std::env::remove_var("WAYLAND_DISPLAY");
        let (x, screen) = x11rb::connect(display.to_str()).expect("the private display");
        let root = x.setup().roots[screen].root;
        Desk { x, root }
    });
    for (there, plugin, slot) in [clap, vst3, lv2] {
        println!("{plugin:?}");
        let mut here = project(&plugin, slot, false);
        if !there || !here.missing_plugins().is_empty() {
            eprintln!("not installed, skipping");
            continue;
        }
        let mut apart = project(&plugin, slot, true);
        assert_eq!(apart.troubles(), []);
        assert!(apart.runs_apart(PLUGIN));
        assert_eq!(apart.plugin_processes().len(), 1);
        let (one, other) = (bounced(&mut here), bounced(&mut apart));
        assert_eq!(apart.troubles(), []);
        let off = one.iter().zip(&other).filter(|(a, b)| a != b).count();
        assert_eq!(
            (one.len(), off),
            (other.len(), 0),
            "it does not sound the same"
        );
        drop((here, apart));
        if let Some(desk) = &desk {
            check_editor(desk, &plugin, slot);
        }
    }
}

/// As `applause_hosts`' own tests do, and for the same reason.
fn leave_before_plugin_destructors() {
    #[cfg(target_env = "gnu")]
    {
        use std::ffi::{c_int, c_void};
        extern "C" {
            fn on_exit(f: extern "C" fn(c_int, *mut c_void), arg: *mut c_void) -> c_int;
            fn _exit(status: c_int) -> !;
        }
        extern "C" fn leave(status: c_int, _: *mut c_void) {
            // SAFETY: takes no pointers and is async-signal-safe.
            unsafe { _exit(status) }
        }
        // SAFETY: `leave` has the signature `on_exit` wants and uses no state;
        // the null argument is never read.
        unsafe { on_exit(leave, std::ptr::null_mut()) };
    }
}
