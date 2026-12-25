//! **An LV2 editor that reads its plugin is gone before the plugin is**, however
//! the plugin goes.
//!
//! Such an editor (JUCE's and some of DPF's) holds a raw pointer to an instance
//! the engine owns. `applause_hosts::lv2_lent` is what makes it safe, and has
//! tests of its own that need no plugin. This one takes real plugins through
//! every way there is to lose one with its editor open, and then through the
//! one way a session never takes: the engine's half dropped first.
//!
//! It opens windows, so it runs only where `APPLAUSE_QA_DISPLAY` names an X
//! server nobody is looking at, and passes without testing anything elsewhere.
//! `APPLAUSE_LV2_EDITORS` is a list of URIs to try instead of the ones below.
//! One test in a binary of its own, because some plugins crash the process as it
//! exits.

#![cfg(all(target_os = "linux", feature = "lv2"))]

use applause_session_shared as _;

use applause_hosts::HostWindow;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{ConnectionExt as _, CreateWindowAux, WindowClass};
use x11rb::rust_connection::RustConnection;

const TRACK: TrackId = TrackId(1);
const PLUGIN: ProcessorId = ProcessorId(7);
const BLOCK: usize = 256;

/// One each from JUCE, from Qt and from DPF.
const EDITORS: [&str; 3] = [
    "urn:juce:TalDub3",
    "http://synthv1.sourceforge.net/lv2",
    "https://distrho.kx.studio/plugins/cardinal#fx",
];

fn config(sample_rate: f32) -> Config {
    Config {
        sample_rate,
        max_block: BLOCK,
        ..Config::default()
    }
}

/// The X server, and windows on it for editors to draw in.
struct Desk {
    x: RustConnection,
    root: u32,
}

impl Desk {
    /// A window for an editor, inside one with a strip above it, which is how the
    /// app does it.
    fn window(&self) -> u32 {
        let (w, h, strip) = (900, 700, 110);
        let outer = self.a_window(self.root, 0, w, h + strip);
        self.a_window(outer, strip as i16, w, h)
    }

    fn a_window(&self, parent: u32, y: i16, w: u16, h: u16) -> u32 {
        let id = self.x.generate_id().unwrap();
        let aux = CreateWindowAux::new();
        let class = WindowClass::INPUT_OUTPUT;
        (self.x)
            .create_window(0, id, parent, 0, y, w, h, 0, class, 0, &aux)
            .unwrap();
        self.x.map_window(id).unwrap().check().unwrap();
        id
    }

    /// Whether an editor has a window in `window`.
    fn drawn_in(&self, window: u32) -> bool {
        let tree = self.x.query_tree(window).unwrap().reply().unwrap();
        !tree.children.is_empty()
    }
}

/// A session with the plugin on a track, its editor open in a window, and a few
/// blocks and frames behind it.
fn open(desk: &Desk, uri: &str) -> Option<(Session, u32)> {
    let mut s = Session::new(config(48_000.0));
    s.edit(TrackCommand::Add {
        id: TRACK,
        kind: TrackKind::Audio,
        name: "t".into(),
    });
    insert(&mut s, PluginRef::Lv2 { uri: uri.into() });
    let window = reopen(desk, &mut s)?;
    Some((s, window))
}

fn insert(s: &mut Session, plugin: PluginRef) {
    s.edit(PluginCommand::Insert {
        track: TRACK,
        slot: PluginSlot::Fx(0),
        id: PLUGIN,
        plugin,
    });
}

fn reopen(desk: &Desk, s: &mut Session) -> Option<u32> {
    let window = desk.window();
    let host = HostWindow {
        x11: window.into(),
        scale: None,
    };
    if let Err(why) = s.open_plugin_gui(PLUGIN, Some(host), "editor") {
        eprintln!("not opened: {why} {:?}", s.missing_plugins());
        return None;
    }
    run(s);
    assert!(
        desk.drawn_in(window),
        "the editor put nothing in its window"
    );
    Some(window)
}

/// A few blocks and a few frames, at about the speed they come.
fn run(s: &mut Session) {
    for _ in 0..12 {
        let (mut l, mut r) = ([0.1; BLOCK], [0.1; BLOCK]);
        s.render(&mut l, &mut r);
        s.poll();
        s.pump_plugin_guis();
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
}

fn check(desk: &Desk, uri: &str) {
    let Some((s, window)) = open(desk, uri) else {
        return;
    };
    // Its tab is closed, with nobody having closed the editor first.
    drop(s);
    assert!(
        !desk.drawn_in(window),
        "{uri}: after its project was dropped"
    );

    let dir = tempfile::tempdir().unwrap();
    let saved = dir.path().join("p.applause");
    Session::new(config(48_000.0)).save(&saved).unwrap();

    type Way<'a> = (&'a str, &'a dyn Fn(&mut Session));
    let ways: [Way; 8] = [
        ("removed", &|s| {
            s.edit(PluginCommand::Remove {
                track: TRACK,
                slot: PluginSlot::Fx(0),
            });
        }),
        ("another in its slot", &|s| {
            s.edit(PluginCommand::Remove {
                track: TRACK,
                slot: PluginSlot::Fx(0),
            });
            insert(s, PluginRef::Builtin(applause_model::plugin::BuiltinId::Eq));
        }),
        ("the insert undone", &|s| drop(s.undo())),
        ("its track deleted", &|s| {
            s.edit(TrackCommand::Remove { id: TRACK });
        }),
        ("another project opened", &|s| {
            s.open(&saved, dir.path()).expect("opens");
        }),
        ("a new project", &|s| drop(s.new_project())),
        ("a new sample rate", &|s| {
            drop(s.open_device_by_hand(config(96_000.0)));
        }),
        ("quitting", &|s| s.close_plugin_guis()),
    ];
    for (way, go) in ways {
        println!("  {way}");
        let (mut s, window) = open(desk, uri).unwrap();
        go(&mut s);
        assert!(!desk.drawn_in(window), "{uri}: {way}: its editor is there");
        assert!(!s.any_plugin_gui_visible(), "{uri}: {way}");
        run(&mut s);
        // Where the plugin is still there, or comes back, so does its editor.
        if way == "the insert undone" {
            s.redo();
        }
        if s.plugin_gui_home(PLUGIN).is_ok() {
            let window = reopen(desk, &mut s).expect("and again");
            s.close_plugin_guis();
            assert!(!desk.drawn_in(window), "{uri}: {way}: the second time");
        }
    }

    println!("  retired by a program swap, with a callback running");
    let (mut s, window) = open(desk, uri).unwrap();
    let (mut player, _input) = s.open_device_by_hand(config(48_000.0));
    // At the rate it had, so the plugin is the same one, and its editor stays.
    assert!(desk.drawn_in(window), "{uri}: the device closed its editor");
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut out = vec![0.0; BLOCK * 2];
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                player.play(&mut out, 2, 48_000.0);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        });
        let pump = |s: &mut Session| {
            for _ in 0..20 {
                s.poll();
                s.pump_plugin_guis();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        pump(&mut s);
        s.undo();
        assert!(!desk.drawn_in(window), "{uri}: undone under a callback");
        pump(&mut s);
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
    });

    println!("  the engine's half first");
    let window = desk.window();
    let mut got = applause_hosts::lv2_host::instantiate_lv2(uri, 48_000.0, BLOCK).unwrap();
    let mut handle = got.handle.take().unwrap();
    let host = HostWindow {
        x11: window.into(),
        scale: None,
    };
    handle.open_gui(Some(host), "editor", &[]).unwrap();
    for _ in 0..5 {
        got.plugin
            .process(&mut [0.1; BLOCK], &mut [0.1; BLOCK], &[]);
        handle.pump_gui();
    }
    std::thread::spawn(move || drop(got.plugin)).join().unwrap();
    for _ in 0..20 {
        handle.pump_gui();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        desk.drawn_in(window),
        "{uri}: still open, on the same plugin"
    );
    handle.close_gui();
    assert!(!desk.drawn_in(window), "{uri}: closed");
}

#[test]
fn an_editor_goes_before_its_plugin_however_the_plugin_goes() {
    leave_before_plugin_destructors();
    let Some(display) = std::env::var_os("APPLAUSE_QA_DISPLAY") else {
        eprintln!("no private display — skipping");
        return;
    };
    // The only test here, and before anything reads them.
    std::env::set_var("DISPLAY", &display);
    std::env::remove_var("WAYLAND_DISPLAY");
    let (x, screen) = x11rb::connect(display.to_str()).expect("the private display");
    let root = x.setup().roots[screen].root;
    let desk = Desk { x, root };
    let asked = std::env::var("APPLAUSE_LV2_EDITORS").ok();
    let editors: Vec<&str> = match &asked {
        Some(list) => list.split_whitespace().collect(),
        None => EDITORS.to_vec(),
    };
    for uri in editors {
        println!("{uri}");
        check(&desk, uri);
    }
}

/// As `applause_hosts`' own tests do, and for the same reason.
fn leave_before_plugin_destructors() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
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
