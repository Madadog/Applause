//! One installed plugin through its whole life, several times over: made, its
//! editor opened and closed, played, let go of, and taken apart.
//!
//! ```text
//! cargo run -p applause-hosts --features clap,lv2,vst3 --example life -- \
//!     clap|vst3|lv2 <bundle, or URI> [--editor] [--apart] [--exit]
//! ```
//!
//! A plugin that cannot take it ends the process, so a list of them is a shell
//! loop. `--exit` leaves by `exit`, with the last instance standing, which runs
//! the destructors of everything loaded. `--apart` does it all in a process of the
//! plugin's own, which a second copy keeps running throughout; a crash of that is
//! reported, and is not the end. Editors open on the display
//! `APPLAUSE_QA_DISPLAY` names and on no other.

use std::time::{Duration, Instant};

use applause_hosts::apart::{child::run_if_child, Keeper, Trouble};
use applause_hosts::{instantiate_desc, GuiHome, HostWindow, Instantiated, PluginHandle};
use applause_plugin::NoteEvent;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, CreateWindowAux, ImageFormat, WindowClass};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

const ROUNDS: usize = 4;

fn main() {
    run_if_child();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let [format, what, ..] = &args[..] else {
        panic!("which format, and which plugin?");
    };
    // What is named and no more: scanning all of a kind would load all of them.
    let offers = match format.as_str() {
        "clap" => applause_hosts::clap_host::scan_clap_bundle(what.as_ref()),
        "vst3" => applause_hosts::vst3_host::scan_vst3_bundle(what.as_ref()),
        _ => applause_hosts::lv2_host::scan_lv2()
            .into_iter()
            .filter(|d| matches!(&d.key, applause_hosts::PluginKey::Lv2 { uri } if uri == what))
            .collect(),
    };
    let Some(desc) = offers.first() else {
        println!("life: nothing in it");
        return;
    };
    let display = std::env::var("APPLAUSE_QA_DISPLAY").ok();
    let screen = display
        .filter(|_| flag("--editor"))
        .map(|d| RustConnection::connect(Some(&d)).expect("a private display"));
    println!("life: loaded {}", desc.name);
    let keeper = flag("--apart").then(Keeper::default);
    let make = || match &keeper {
        Some(k) => k.make(&desc.key.plugin_ref(), 48_000.0, 512, false),
        None => instantiate_desc(desc, 48_000.0, 512),
    };
    let _other = keeper.as_ref().map(|_| make());
    for round in 0..ROUNDS {
        let pid = keeper.as_ref().and_then(|k| Some(k.running().first()?.1));
        println!("life: {round} {}", live(&make, pid, screen.as_ref()));
    }
    println!("life: done");
    if !flag("--exit") {
        applause_hosts::leave(0);
    }
}

fn live(
    make: &dyn Fn() -> Result<Instantiated, String>,
    pid: Option<u32>,
    screen: Option<&(RustConnection, usize)>,
) -> String {
    let from = Instant::now();
    let made = match make() {
        Ok(made) => made,
        Err(why) => return format!("not made: {why}"),
    };
    let took = from.elapsed().as_millis();
    let mut handle = made.handle.expect("a hosted plugin has a handle");
    let shown = screen.map_or("no editor asked for".into(), |s| show(&mut handle, s));
    let mut plugin = made.plugin;
    let played = std::thread::spawn(move || {
        let note = [NoteEvent::On {
            frame: 0,
            pitch: 60,
            velocity: 0.8,
            channel: 0,
        }];
        for block in 0..20 {
            let (mut l, mut r) = ([0.1; 300], [0.1; 300]);
            let notes = if block == 0 { &note[..] } else { &[] };
            plugin.process(&mut l, &mut r, notes);
        }
        plugin
    });
    let plugin = played.join().expect("it plays");
    let trouble = match &handle {
        PluginHandle::Apart(h) => h.trouble(),
        _ => None,
    };
    // As the session and the engine do it: the handle, and then the rest on a
    // thread of the engine's, with knobs moved up to the last moment.
    drop(handle);
    std::thread::spawn(move || drop(plugin)).join().unwrap();
    let (from, mut longest) = (Instant::now(), Duration::ZERO);
    while from.elapsed() < Duration::from_millis(600) {
        let before = Instant::now();
        applause_hosts::tidy();
        longest = longest.max(before.elapsed());
        std::thread::sleep(Duration::from_millis(16));
    }
    let longest = longest.as_secs_f64() * 1e3;
    let memory = memory(pid.unwrap_or(std::process::id()));
    let trouble = match trouble {
        Some(Trouble::Ended(how)) => format!("; ENDED: {how}"),
        Some(Trouble::Quiet) => "; QUIET".into(),
        None => String::new(),
    };
    format!("made in {took} ms; {shown}; longest frame {longest:.1} ms; {memory} MB{trouble}")
}

/// What a process has in memory.
fn memory(pid: u32) -> u64 {
    let held = std::fs::read_to_string(format!("/proc/{pid}/statm")).unwrap_or_default();
    let pages = held.split(' ').nth(1).and_then(|n| n.parse::<u64>().ok());
    pages.unwrap_or(0) * 4096 / 1_000_000
}

fn show(handle: &mut PluginHandle, (x, screen): &(RustConnection, usize)) -> String {
    let home = match handle.gui_home() {
        Ok(home) => home,
        Err(why) => return why,
    };
    let window = x.generate_id().unwrap();
    let root = x.setup().roots[*screen].root;
    let (depth, class, aux) = (
        0,
        WindowClass::INPUT_OUTPUT,
        CreateWindowAux::new().override_redirect(1),
    );
    x.create_window(depth, window, root, 0, 0, 900, 700, 0, class, 0, &aux)
        .unwrap();
    x.map_window(window).unwrap();
    x.sync().unwrap();
    let host = (home == GuiHome::Embedded).then_some(HostWindow {
        x11: window.into(),
        scale: None,
    });
    let opened = handle.open_gui(host, "life", &[]);
    let hold = std::env::var("LIFE_HOLD").map_or(800, |ms| ms.parse().expect("milliseconds"));
    let from = Instant::now();
    while opened.is_ok() && from.elapsed() < Duration::from_millis(hold) {
        handle.pump_gui();
        std::thread::sleep(Duration::from_millis(16));
    }
    let colours = colours(x, window);
    handle.close_gui();
    x.destroy_window(window).unwrap();
    x.sync().unwrap();
    match opened {
        Ok(_) if host.is_none() => "editor opened and closed, in a window of its own".into(),
        Ok(_) => format!("editor drew in {colours} colours, and closed"),
        Err(why) => why,
    }
}

/// How many the window has on it, a blank one having one.
fn colours(x: &RustConnection, window: u32) -> usize {
    let whole = x.get_image(ImageFormat::Z_PIXMAP, window, 0, 0, 900, 700, !0);
    let Some(image) = whole.ok().and_then(|asked| asked.reply().ok()) else {
        return 0;
    };
    let seen: std::collections::BTreeSet<&[u8]> = image.data.chunks(4).collect();
    seen.len()
}
