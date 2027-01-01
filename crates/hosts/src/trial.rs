//! **An editor, tried out where it can do no harm.**
//!
//! An editor is the largest piece of somebody else's code a host runs, and some
//! cannot be opened at all: one divides by zero as it is built, in every host.
//! Which ones is not for a list to know. This opens one, into a window that is
//! never shown, and the process it does it in is either still there afterwards
//! or not. It is called by a process that can be spared (`applause-scan`).

use std::time::{Duration, Instant};

use applause_plugin::PluginRef;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, CreateWindowAux, WindowClass};
use x11rb::wrapper::ConnectionExt as _;

use crate::{instantiate_plugin_ref, GuiHome, HostWindow};

/// How long it is left open. Toolkits put the end of their setting up, and the
/// first drawing, off until they are first called back.
const HELD: Duration = Duration::from_millis(400);

/// Whether there is a display to try an editor on. Without one nothing would be
/// learned.
pub fn can_try_editors() -> bool {
    x11rb::connect(None).is_ok()
}

/// Make `plugin`, open its editor, run it for a moment, and leave everything as
/// it is: the process is about to end.
///
/// An editor with a window of its own is not tried, because it would be seen.
/// An `Err` is a plugin that says no, which it can say to the user as well.
pub fn try_editor(plugin: &PluginRef) -> Result<(), String> {
    let made = instantiate_plugin_ref(plugin, 48_000.0, 512, false)?;
    let mut handle = made.handle.ok_or("a plugin of our own")?;
    // Never freed: this is about opening it.
    std::mem::forget(made.plugin);
    if handle.gui_home()? != GuiHome::Embedded {
        return Ok(());
    }
    let (x, screen) = x11rb::connect(None).map_err(|e| e.to_string())?;
    let parent = window(&x, screen).map_err(|e| e.to_string())?;
    let host = HostWindow {
        x11: parent.into(),
        scale: None,
    };
    let opened = handle.open_gui(Some(host), "", &[]);
    let from = Instant::now();
    while opened.is_ok() && from.elapsed() < HELD {
        handle.pump_gui();
        std::thread::sleep(Duration::from_millis(10));
    }
    std::mem::forget((handle, x));
    opened.map(|_| ())
}

/// A window nobody maps.
fn window(x: &impl Connection, screen: usize) -> Result<u32, Box<dyn std::error::Error>> {
    let window = x.generate_id()?;
    let root = x.setup().roots[screen].root;
    let aux = CreateWindowAux::new();
    let class = WindowClass::INPUT_OUTPUT;
    x.create_window(0, window, root, 0, 0, 900, 700, 0, class, 0, &aux)?;
    x.sync()?;
    Ok(window)
}
