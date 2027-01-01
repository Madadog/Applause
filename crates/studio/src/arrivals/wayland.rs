//! **Files dragged over the window on Wayland**, of which what opens the window (winit 0.30)
//! tells nothing.
//!
//! The window's own connection is listened to a second time, on a thread of its own, as
//! what reads the clipboard does. Here the desktop says where the files are at every moment,
//! so they are carried over the window as what is dragged out of the browser at the side is,
//! and what would take them lights up.
//!
//! # The clipboard has a device too
//!
//! A program asks for a *data device* and hears of the clipboard and of what is dragged
//! through it. Two in one program are allowed, and most desktops tell both. GNOME's tells
//! one of a drag, whichever is first in a list that it turns round whenever the program
//! gets the keyboard, and it takes one out of that list for good if another is asked for
//! while the program does not have the keyboard: the clipboard would be dead. So there
//! ours are asked for when the keyboard has just come, and there are two, one either side of
//! the clipboard's: then one of them is first whichever way round the list is. The second
//! can be asked for only when the keyboard comes back, so the first time files are brought
//! to a window that has never been left, GNOME may say that they cannot go there.

use std::ffi::OsString;
use std::io::Read;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use wayland_client::backend::Backend;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_callback::WlCallback;
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle, WEnum};

use super::Heard;

/// What a file manager calls a list of files.
const FILES: &str = "text/uri-list";

/// More than any list of files is, in bytes.
const MOST: u64 = 4 << 20;

/// Listens until it is dropped, which has to be before the connection is closed.
pub struct Listening {
    stop: Arc<AtomicBool>,
    connection: Connection,
    queue: QueueHandle<State>,
    thread: Option<JoinHandle<()>>,
}

impl Listening {
    /// Listen for what is dragged over the surface `window` of the connection `display`.
    ///
    /// # Safety
    ///
    /// Both are pointers of libwayland's, and the connection has to stay open until what
    /// this returns has been dropped.
    pub unsafe fn to(
        display: *mut std::ffi::c_void,
        window: *mut std::ffi::c_void,
        heard: Heard,
    ) -> Option<Self> {
        // SAFETY: as the caller says.
        let backend = unsafe { Backend::from_foreign_display(display.cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, mut events) = registry_queue_init::<State>(&connection).ok()?;
        let queue = events.handle();
        let seat: WlSeat = globals.bind(&queue, 1..=5, ()).ok()?;
        let manager: WlDataDeviceManager = globals.bind(&queue, 1..=3, ()).ok()?;
        let is_gnome =
            globals.contents().with_list(|all| all.iter().any(|g| g.interface == "gtk_shell1"));
        let stop = Arc::new(AtomicBool::new(false));
        let mut state = State {
            window: window as usize,
            heard,
            seat,
            manager,
            is_gnome,
            devices: Vec::new(),
            offers: Vec::new(),
            over: None,
        };
        if !is_gnome {
            state.another(&queue);
        }
        let stopped = Arc::clone(&stop);
        let listen = move || {
            while !stopped.load(Ordering::Acquire) && events.blocking_dispatch(&mut state).is_ok() {
            }
        };
        let thread = std::thread::Builder::new().name("files over the window".into());
        let thread = Some(thread.spawn(listen).ok()?);
        Some(Self { stop, connection, queue, thread })
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Anything that is answered wakes it.
        self.connection.display().sync(&self.queue, ());
        let _ = self.connection.flush();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What is offered by another program: the clipboard, or what it is dragging.
#[derive(Debug)]
struct Offer {
    it: WlDataOffer,
    files: bool,
}

/// How far a drag that is over the window has come.
#[derive(Debug, Default)]
struct Progress {
    read: bool,
    dropped: bool,
}

struct State {
    window: usize,
    heard: Heard,
    seat: WlSeat,
    manager: WlDataDeviceManager,
    is_gnome: bool,
    devices: Vec<WlDataDevice>,
    offers: Vec<Offer>,
    /// The device and the offer of what is over the window, if it is files.
    over: Option<(WlDataDevice, WlDataOffer, Arc<Mutex<Progress>>)>,
}

impl State {
    fn another(&mut self, queue: &QueueHandle<Self>) {
        self.devices.push(self.manager.get_data_device(&self.seat, queue, ()));
    }

    /// Let go of an offer, if it is still there.
    fn forget(&mut self, offer: &WlDataOffer) {
        if let Some(k) = self.offers.iter().position(|o| o.it == *offer) {
            self.offers.remove(k).it.destroy();
        }
    }

    /// Something was brought over the window.
    fn entered(&mut self, device: &WlDataDevice, serial: u32, offer: WlDataOffer, at: (f64, f64)) {
        if !self.offers.iter().any(|o| o.it == offer && o.files) {
            return;
        }
        // Said to every device there is, and wanted by each.
        offer.accept(serial, Some(FILES.into()));
        if offer.version() >= 3 {
            offer.set_actions(DndAction::Copy, DndAction::Copy);
        }
        if self.over.is_some() {
            return;
        }
        let progress = Arc::new(Mutex::new(Progress::default()));
        let drag = self.heard.begin(at);
        self.over = Some((device.clone(), offer.clone(), Arc::clone(&progress)));
        let Ok((mut from, to)) = std::io::pipe() else { return };
        offer.receive(FILES.into(), to.as_fd());
        drop(to);
        let heard = self.heard.clone();
        // The other program writes when it likes, or never.
        let read = move || {
            let mut list = Vec::new();
            let _ = (&mut from).take(MOST).read_to_end(&mut list);
            heard.read(drag, paths(&list));
            let mut progress = progress.lock().unwrap_or_else(|e| e.into_inner());
            progress.read = true;
            if progress.dropped {
                done(&offer);
            }
        };
        let _ = std::thread::Builder::new().name("files over the window: which".into()).spawn(read);
    }
}

/// What was dropped has been read.
fn done(offer: &WlDataOffer) {
    if offer.version() >= 3 {
        offer.finish();
    }
    offer.destroy();
    if let Some(backend) = offer.backend().upgrade() {
        let _ = Connection::from_backend(backend).flush();
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        device: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_data_device::Event as E;
        let ours = |state: &Self| state.over.as_ref().is_some_and(|o| o.0 == *device);
        match event {
            E::DataOffer { id } => state.offers.push(Offer { it: id, files: false }),
            E::Enter { serial, surface, x, y, id: Some(offer) } => {
                match surface.id().as_ptr() as usize == state.window {
                    true => state.entered(device, serial, offer, (x, y)),
                    false => state.forget(&offer),
                }
            }
            E::Motion { x, y, .. } if ours(state) => state.heard.moved((x, y)),
            E::Leave => {
                if ours(state) {
                    let (_, offer, _) = state.over.take().expect("just asked");
                    state.heard.gone();
                    state.forget(&offer);
                }
            }
            E::Drop if ours(state) => {
                let (_, offer, progress) = state.over.take().expect("just asked");
                state.heard.let_go();
                state.offers.retain(|o| o.it != offer);
                let mut progress = progress.lock().unwrap_or_else(|e| e.into_inner());
                progress.dropped = true;
                if progress.read {
                    done(&offer);
                }
            }
            // The clipboard, which is another's to read.
            E::Selection { id: Some(offer) } => state.forget(&offer),
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for State {
    fn event(
        state: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            let of = state.offers.iter_mut().find(|o| o.it == *offer);
            if let Some(of) = of.filter(|_| mime_type == FILES) {
                of.files = true;
            }
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        // Only to know when the keyboard comes.
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event {
            if state.is_gnome && has.contains(wl_seat::Capability::Keyboard) {
                seat.get_keyboard(queue, ());
            }
        }
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_keyboard::Event::Enter { .. }) && state.devices.len() < 2 {
            state.another(queue);
        }
    }
}

/// What has nothing to say that matters here.
macro_rules! silent {
    ($($what:ty, $with:ty);*) => {$(
        impl Dispatch<$what, $with> for State {
            fn event(
                _: &mut Self,
                _: &$what,
                _: <$what as Proxy>::Event,
                _: &$with,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}

silent!(WlRegistry, GlobalListContents; WlDataDeviceManager, (); WlCallback, ());

/// The files of this machine in a list of them.
fn paths(list: &[u8]) -> Vec<PathBuf> {
    let lines = list.split(|b| matches!(b, b'\r' | b'\n' | 0));
    lines.filter_map(path).collect()
}

/// A file by its address, `file:///a%20place` or with the name of a machine.
fn path(line: &[u8]) -> Option<PathBuf> {
    let after = line.strip_prefix(b"file:")?;
    let after = match after.strip_prefix(b"//") {
        Some(rest) => &rest[rest.iter().position(|b| *b == b'/')?..],
        None => after,
    };
    let digit = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
    let (mut all, mut k) = (Vec::with_capacity(after.len()), 0);
    while k < after.len() {
        match (after[k], digit(after.get(k + 1)), digit(after.get(k + 2))) {
            (b'%', Some(a), Some(b)) => {
                all.push((a * 16 + b) as u8);
                k += 3;
            }
            (b, ..) => {
                all.push(b);
                k += 1;
            }
        }
    }
    all.starts_with(b"/").then(|| PathBuf::from(OsString::from_vec(all)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_files_is_read() {
        let list = b"# a word\r\nfile:///home/a/B%C3%A4r%201.wav\r\nfile://host/x/100%.mid\n\
            https://a.b/c.wav\r\nfile:/plain\r\n\0";
        let want = ["/home/a/B\u{e4}r 1.wav", "/x/100%.mid", "/plain"].map(PathBuf::from);
        assert_eq!(paths(list), want);
    }
}
