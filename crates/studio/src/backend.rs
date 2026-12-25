//! **Which windowing system the app itself talks to.**
//!
//! A plugin's own editor on Linux is an **X11 child window**: the plugin is
//! handed a window id and parents into it, so something in the process has to
//! be an X client. That does not have to be the app. [`crate::native`] opens
//! its own connection to the X server for plugin windows, so on a Wayland
//! desktop the app is a native Wayland client and each plugin editor is an
//! XWayland window — two window systems in one process.
//!
//! `APPLAUSE_FORCE_X11=1` puts the whole app through XWayland instead.
//!
//! One trap when debugging this: a compositor sends no frame callbacks to a
//! surface nobody can see, so an occluded or sleeping-screen app stops after
//! one pass and any `egui::Window` it opens never appears. That looks like a
//! Wayland rendering bug and is not one.
//! [`crate::event_loop`] is what keeps the plugin editors going meanwhile.

/// What winit will end up talking to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// A native Wayland surface. Plugin editors are XWayland windows of ours.
    Wayland,
    /// X11 — either a real X session, or XWayland with the Wayland environment
    /// taken away from the process.
    X11,
}

/// The decision, and the one thing that follows from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub backend: Backend,
    /// Whether a plugin can be given a window of its own at all. That needs an
    /// X server, whatever the app itself draws through.
    pub editors: bool,
}

/// The rule, with the environment already read: `wayland` is a Wayland session,
/// `display` an X server to talk to (XWayland counts, and is the usual case),
/// `forced` the opt-out.
///
/// Separated from [`pick`] because a rule that is only reachable by setting
/// process-wide environment variables is a rule nothing can test.
pub fn plan(wayland: bool, display: bool, forced: bool) -> Plan {
    // Forcing X11 without an X server is ignored: clearing the Wayland
    // variables would leave winit with nothing at all, and the window would
    // never open.
    let x11 = !wayland || (forced && display);
    Plan {
        backend: if x11 { Backend::X11 } else { Backend::Wayland },
        editors: display,
    }
}

/// Read the environment, apply the plan to it, and say what was decided.
///
/// Called before the event loop is built, because the only way to choose a
/// winit backend on Linux is the environment it reads: `WAYLAND_DISPLAY` or
/// `WAYLAND_SOCKET` means Wayland, otherwise `DISPLAY` means X11 (the old
/// `WINIT_UNIX_BACKEND` override was removed in winit 0.29). So the X11 branch
/// is the programmatic form of `WAYLAND_DISPLAY= studio`.
pub fn pick() -> Plan {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var_os("WAYLAND_SOCKET").is_some();
    let display = std::env::var_os("DISPLAY").is_some();
    let forced = std::env::var_os("APPLAUSE_FORCE_X11").is_some();

    let plan = plan(wayland, display, forced);
    if wayland && plan.backend == Backend::X11 {
        // SAFETY: single-threaded, before the event loop or any audio thread
        // exists — `main` calls this first and does nothing else beforehand.
        unsafe {
            std::env::remove_var("WAYLAND_DISPLAY");
            std::env::remove_var("WAYLAND_SOCKET");
        }
    }
    plan
}

/// Take the desktop out of this process's environment, so that nothing in it
/// can open a window: not the app, not a plugin's editor, not a toolkit inside
/// a plugin. `display` is an X server to use instead, one nobody is looking
/// at, for a script about plugin editors.
///
/// Called first thing, like [`pick`], and before it.
pub fn leave_the_desktop(display: Option<std::ffi::OsString>) {
    // SAFETY: as in `pick`: single-threaded, before anything reads them.
    unsafe {
        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::remove_var("WAYLAND_SOCKET");
        match display {
            Some(d) => std::env::set_var("DISPLAY", d),
            None => std::env::remove_var("DISPLAY"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wayland_session_is_a_wayland_app_and_still_has_editors() {
        assert_eq!(
            plan(true, true, false),
            Plan {
                backend: Backend::Wayland,
                editors: true
            }
        );
    }

    #[test]
    fn the_opt_out_puts_the_whole_app_back_through_xwayland() {
        assert_eq!(
            plan(true, true, true),
            Plan {
                backend: Backend::X11,
                editors: true
            }
        );
    }

    /// A Wayland session with no X server at all: the app is fine and plugin
    /// editors are not available, which is a sentence the app can say.
    #[test]
    fn without_an_x_server_a_wayland_app_loses_only_its_plugin_editors() {
        assert_eq!(
            plan(true, false, false),
            Plan {
                backend: Backend::Wayland,
                editors: false
            }
        );
    }

    /// Forcing X11 there cannot be honoured: there is nothing to fall through
    /// to.
    #[test]
    fn forcing_x11_with_no_x_server_changes_nothing() {
        assert_eq!(plan(true, false, true), plan(true, false, false));
    }

    #[test]
    fn an_x11_session_is_untouched_either_way() {
        for forced in [false, true] {
            assert_eq!(
                plan(false, true, forced),
                Plan {
                    backend: Backend::X11,
                    editors: true
                }
            );
        }
    }

    /// Nothing at all: no Wayland, no X. The app will not start, but the plan
    /// still has to be a plan — and it must not claim editors are available.
    #[test]
    fn no_display_of_any_kind_promises_nothing() {
        assert_eq!(
            plan(false, false, false),
            Plan {
                backend: Backend::X11,
                editors: false
            }
        );
    }
}
