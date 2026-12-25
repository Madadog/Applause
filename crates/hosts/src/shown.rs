//! **An editor that has opened is shown.**
//!
//! An editor makes a window inside ours, and somebody has to show it. Most do it
//! themselves. Some leave it to the host, as X's rules for one program's window
//! inside another's allow: EnvelopedSine and FDN64Reverb open, say that all is
//! well, and were a black window.
//!
//! So when an editor is open and nothing of it is shown, what it made is. **Not
//! at once**: fabla2 shows its own when it is first called back, and shown
//! before that it misses the first drawing and stays blank.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::xproto::{ConnectionExt as _, MapState, WindowClass};
use x11rb::wrapper::ConnectionExt as _;

/// How long an editor has, from the first time it is called back.
const ITS_TURN: Duration = Duration::from_millis(500);

/// The windows editors were opened in, and when each was first called back.
static OPENED: Mutex<Vec<(u32, Option<Instant>)>> = Mutex::new(Vec::new());
/// Whether there are any, which is asked at every tick of every plugin.
static ANY: AtomicBool = AtomicBool::new(false);

/// Call when an editor is open in `window`.
pub(crate) fn opened(window: u32) {
    let mut opened = OPENED.lock().unwrap_or_else(|e| e.into_inner());
    opened.retain(|(w, _)| *w != window);
    opened.push((window, None));
    ANY.store(true, Ordering::Release);
}

/// Call when editors have been called back.
pub(crate) fn tick() {
    if !ANY.load(Ordering::Acquire) {
        return;
    }
    for window in due(Instant::now()) {
        if let Ok((x, _)) = x11rb::connect(None) {
            // A window that has gone meanwhile has nothing to show.
            let _ = show(&x, window);
        }
    }
}

fn due(now: Instant) -> Vec<u32> {
    let mut opened = OPENED.lock().unwrap_or_else(|e| e.into_inner());
    let mut due = Vec::new();
    opened.retain_mut(|(window, since)| {
        let over = now.duration_since(*since.get_or_insert(now)) >= ITS_TURN;
        if over {
            due.push(*window);
        }
        !over
    });
    ANY.store(!opened.is_empty(), Ordering::Release);
    due
}

fn show(x: &impl Connection, window: u32) -> Result<(), ReplyError> {
    let mut hidden = Vec::new();
    for child in x.query_tree(window)?.reply()?.children {
        let is = x.get_window_attributes(child)?.reply()?;
        if is.map_state != MapState::UNMAPPED {
            return Ok(()); // it sees to that itself
        }
        if is.class == WindowClass::INPUT_OUTPUT {
            hidden.push(child);
        }
    }
    for child in hidden {
        x.map_window(child)?;
    }
    x.sync()
}

#[cfg(test)]
mod tests {
    use super::*;
    use x11rb::protocol::xproto::CreateWindowAux;

    #[test]
    fn an_editor_has_its_turn_first_and_it_starts_when_it_is_called_back() {
        // A number no window has, as other tests open editors too.
        let ours = u32::MAX;
        let first = Instant::now() + Duration::from_secs(3600);
        opened(ours);
        assert!(!due(first).contains(&ours));
        assert!(!due(first + ITS_TURN / 2).contains(&ours));
        assert!(due(first + ITS_TURN).contains(&ours));
        assert!(!due(first + ITS_TURN * 2).contains(&ours), "once");
    }

    /// On a display nobody is looking at, and nowhere else.
    #[test]
    fn what_an_editor_leaves_hidden_is_shown_and_what_it_hides_stays_so() {
        let Ok(display) = std::env::var("APPLAUSE_QA_DISPLAY") else {
            return;
        };
        let (x, screen) = x11rb::connect(Some(&display)).unwrap();
        let root = x.setup().roots[screen].root;
        let window = |parent| {
            let id = x.generate_id().unwrap();
            let (class, aux) = (WindowClass::INPUT_OUTPUT, CreateWindowAux::new());
            x.create_window(0, id, parent, 0, 0, 9, 9, 0, class, 0, &aux)
                .unwrap();
            id
        };
        let hidden = |id| {
            let is = x.get_window_attributes(id).unwrap().reply().unwrap();
            is.map_state == MapState::UNMAPPED
        };

        let ours = window(root);
        show(&x, ours).unwrap();
        let theirs = window(ours);
        assert!(hidden(theirs));
        show(&x, ours).unwrap();
        assert!(!hidden(theirs));

        let spare = window(ours);
        show(&x, ours).unwrap();
        assert!(
            hidden(spare),
            "something is shown, so it is hidden on purpose"
        );
    }
}
