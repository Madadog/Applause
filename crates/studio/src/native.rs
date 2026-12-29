//! **The window a plugin's own editor draws into.**
//!
//! Most plugin editors do not own a window. They are handed one — an X11 window
//! id — and they parent a child into it, draw with their own toolkit, and ask
//! the host to resize it. Somebody has to *be* that host, and on this side of
//! the boundary that is us: the session negotiates with the plugin, and the
//! frontend, which is the only layer that knows what a window is, provides one.
//!
//! # Why this is not a boundary violation
//!
//! This crate may not depend on `applause-hosts` (boundary law 2), and it does
//! not. What crosses is an [`applause_session::HostWindow`] — an integer and a
//! scale factor. No plugin type, no handle, no lifetime: the session owns the
//! editor and closes it, and this owns the frame around it.
//!
//! # Why not an egui viewport
//!
//! egui can open a second OS window, but nothing public hands back its X11 id —
//! eframe exposes a raw handle for the *main* window only. A window whose only
//! job is to be a rectangle a plugin draws into needs no egui in it anyway: it
//! never paints, and everything it does is in the twenty X11 calls below.
//!
//! # What a window has to do
//!
//! Exist, be titled, be sized to what the plugin asked for, tell us when the
//! user clicks its close button — and **unmap rather than die** when they do:
//! a CLAP editor is hidden by a close and kept, and a reopen shows the same
//! editor in the same window. An editor that cannot be hidden is destroyed, and
//! its window with it, and so is every editor whose plugin goes away.
//!
//! # The window inside it
//!
//! The plugin is not handed this window but one inside it, so that there is
//! room above for a strip of ours ([`crate::over`]): how loud it is, its
//! switches, the keys it is played. The plugin cannot tell. It asks for a size
//! and gets it, and the window around it is taller by the strip; a user who
//! drags the window's edge gives the plugin what the strip leaves. A strip of
//! no height is the same window with nothing above the plugin.
//!
//! The strip is pixels sent to the server and a pointer reported back, and no
//! more: no second toolkit, no graphics card, nothing that touches the plugin's
//! window or its connection.
//!
//! # Platform
//!
//! X11 only — **and the app around it need not be**. On a Wayland desktop
//! ([`crate::backend`]) these are XWayland windows belonging to a process whose
//! own window is a Wayland surface. The one thing that costs is stacking: two
//! window systems share no stack, so bringing an editor to the front is a
//! request to the window manager and not a raise (see `present`).
//!
//! On a session with no X server at all there is nothing to connect to and
//! [`Windows::open`] fails with that as its reason — which the app turns into a
//! status line and the generic parameter editor, rather than into nothing
//! happening.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use x11rb::connection::{Connection, RequestConnection as _};
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, CreateGCAux,
    CreateWindowAux, EventMask, ImageFormat, ImageOrder, NotifyMode, PropMode, Screen, StackMode,
    WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::COPY_DEPTH_FROM_PARENT;

use applause_model::ids::ProcessorId;

/// What a window is sized to before the plugin says otherwise. Nothing shows
/// through it — the plugin's child covers it — so this only decides how big the
/// frame is for the fraction of a second before the first resize, and for the
/// plugins that never ask.
const DEFAULT_SIZE: (u32, u32) = (640, 480);

/// What the app is called, for the window manager's benefit. `WM_CLASS` is how
/// a taskbar labels a window and how a WM rule finds one.
const WM_CLASS: &[u8] = b"applause\0Applause\0";

/// One host window, and whether it is currently on screen.
struct Win {
    id: u32,
    /// The one in it that the plugin has.
    inner: u32,
    /// How much of the top of it is ours, in pixels.
    strip: u32,
    /// How big it is, as far as anybody has said.
    size: (u32, u32),
    /// How big we last asked for it to be, and when. See [`Win::settling`].
    asked: ((u32, u32), Instant),
    /// How high the plugin asked to be.
    want: u32,
    /// How high the screen was when it was opened.
    screen: u32,
    /// False while hidden-and-kept: the editor is still built and still
    /// parented here, and a reopen only has to map this again.
    mapped: bool,
}

/// How long a window manager may take over a size it was asked for.
const SETTLES: Duration = Duration::from_secs(1);

impl Win {
    /// How big it is going to be. While a window is being put on the screen the
    /// window manager goes on saying what it was before, so for a moment what was
    /// asked for is nearer the truth than what was heard.
    fn settling(&self, now: Instant) -> (u32, u32) {
        let (asked, when) = self.asked;
        match now.saturating_duration_since(when) < SETTLES {
            true => asked,
            false => self.size,
        }
    }

    /// Keep `high` pixels for a strip, with the plugin's part as high as it was.
    fn keep_strip(&mut self, high: u32, now: Instant) {
        let (wide, tall) = self.settling(now);
        self.size = (wide, (tall + high).saturating_sub(self.strip).max(1));
        self.strip = high;
        self.asked = (self.size, now);
    }
}

/// A window that stopped being available, and whether it still exists.
///
/// The difference matters to the editor inside it. A close *button* leaves the
/// window there to be shown again; a window destroyed under us takes the
/// plugin's child with it, so the editor has to be destroyed rather than
/// hidden, or the next open shows the plugin an id that no longer names
/// anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shut {
    pub processor: ProcessorId,
    pub gone: bool,
}

/// What happened on a strip, in its own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Moved(f32, f32),
    /// The left button, down or up.
    Button(f32, f32, bool),
    /// Notches of a wheel, up and to the left being more.
    Wheel(f32, f32),
    Left,
    /// What was drawn there is gone.
    Exposed,
}

/// The X11 windows this app is lending to plugin editors, one per processor.
///
/// The connection is opened on first use and never on a startup path: an app
/// whose user never opens a plugin editor never talks to X for this at all,
/// and a headless test cannot accidentally acquire a display.
#[derive(Default)]
pub struct Windows {
    conn: Option<Conn>,
    open: BTreeMap<ProcessorId, Win>,
    /// Whether the windows are kept above others — see [`Windows::keep_above`].
    above: bool,
    /// What happened on their strips since anybody asked.
    touched: Vec<(ProcessorId, Touch)>,
}

/// The connection, and the atoms that make a window closeable and frontable.
struct Conn {
    conn: RustConnection,
    root: u32,
    visual: u32,
    wm_protocols: u32,
    wm_delete: u32,
    utf8: u32,
    net_wm_name: u32,
    net_active: u32,
    net_wm_state: u32,
    net_wm_state_above: u32,
    /// For drawing strips, and the depth of a window to draw on. `None` on a
    /// screen whose pixels are not the usual three bytes and one over.
    paint: Option<(u32, u8)>,
}

impl Windows {
    /// Open (or re-show) the window for `processor`, sized to `size` if it is
    /// new. Returns its X11 id, which is what the session hands the plugin.
    ///
    /// Re-showing is the interesting half: a window kept from a previous open
    /// still has the plugin's child inside it, so mapping it back is cheaper
    /// and, for some plugins, the only thing that works.
    pub fn open(
        &mut self,
        processor: ProcessorId,
        title: &str,
        size: Option<(u32, u32)>,
    ) -> Result<u64, String> {
        if let Some(win) = self.open.get_mut(&processor) {
            let (id, inner) = (win.id, win.inner);
            let c = self.conn.as_ref().ok_or("no X11 connection")?;
            if !win.mapped {
                // A window manager forgets a withdrawn window's state, so it
                // is said again before the window comes back.
                if self.above {
                    initial_above(c, id);
                }
                c.conn.map_window(id).map_err(err)?;
                win.mapped = true;
            }
            // Asking for an editor that is already open means "show me it", and
            // a window buried behind the DAW answers that with nothing at all.
            present(c, id);
            c.conn.flush().map_err(err)?;
            return Ok(inner as u64);
        }

        let (w, h) = size.unwrap_or(DEFAULT_SIZE);
        let above = self.above;
        let c = self.connect()?;
        let id = c.conn.generate_id().map_err(err)?;
        c.conn
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                id,
                c.root,
                0,
                0,
                w.max(1) as u16,
                h.max(1) as u16,
                0,
                WindowClass::INPUT_OUTPUT,
                c.visual,
                // `STRUCTURE_NOTIFY` is what makes a close button reach us at
                // all; `SUBSTRUCTURE_NOTIFY` is how we hear about the plugin's
                // child arriving.
                // The rest is for the strip. What lands on the plugin stays there:
                // the window in between passes none of it up.
                &CreateWindowAux::new().event_mask(
                    EventMask::STRUCTURE_NOTIFY
                        | EventMask::SUBSTRUCTURE_NOTIFY
                        | EventMask::EXPOSURE
                        | EventMask::BUTTON_PRESS
                        | EventMask::BUTTON_RELEASE
                        | EventMask::POINTER_MOTION
                        | EventMask::LEAVE_WINDOW,
                ),
            )
            .map_err(err)?;
        let inner = c.conn.generate_id().map_err(err)?;
        c.conn
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                inner,
                id,
                0,
                0,
                w.max(1) as u16,
                h.max(1) as u16,
                0,
                WindowClass::INPUT_OUTPUT,
                c.visual,
                &CreateWindowAux::new().do_not_propogate_mask(
                    EventMask::BUTTON_PRESS
                        | EventMask::BUTTON_RELEASE
                        | EventMask::POINTER_MOTION
                        | EventMask::BUTTON_MOTION,
                ),
            )
            .map_err(err)?;
        c.conn.map_window(inner).map_err(err)?;

        // Both names: `WM_NAME` for the window manager's own list, and
        // `_NET_WM_NAME` in UTF-8 for everything written this century.
        c.conn
            .change_property8::<u32, u32>(
                PropMode::REPLACE,
                id,
                AtomEnum::WM_NAME.into(),
                AtomEnum::STRING.into(),
                title.as_bytes(),
            )
            .map_err(err)?;
        c.conn
            .change_property8(
                PropMode::REPLACE,
                id,
                c.net_wm_name,
                c.utf8,
                title.as_bytes(),
            )
            .map_err(err)?;
        c.conn
            .change_property8::<u32, u32>(
                PropMode::REPLACE,
                id,
                AtomEnum::WM_CLASS.into(),
                AtomEnum::STRING.into(),
                WM_CLASS,
            )
            .map_err(err)?;
        // Without this the window manager kills the *client* when the close
        // button is pressed — and the client is the whole DAW.
        c.conn
            .change_property32::<u32, u32>(
                PropMode::REPLACE,
                id,
                c.wm_protocols,
                AtomEnum::ATOM.into(),
                &[c.wm_delete],
            )
            .map_err(err)?;

        if above {
            initial_above(c, id);
        }
        c.conn.map_window(id).map_err(err)?;
        // In front of the DAW, like every other editor: a window that opened
        // behind it is one the user has to go and find.
        present(c, id);
        // Flushed before the id is handed over: the plugin looks this window up
        // on *its own* X connection, and an unflushed request is a window the
        // server has not heard of yet.
        c.conn.flush().map_err(err)?;

        let win = Win {
            id,
            inner,
            strip: 0,
            size: (w, h),
            asked: ((w, h), Instant::now()),
            want: h,
            screen: c.screen(),
            mapped: true,
        };
        self.open.insert(processor, win);
        Ok(inner as u64)
    }

    /// Give the plugin this much room — what its own resize request turns into —
    /// with the strip on top of it. A no-op for a processor with no window.
    pub fn resize(&mut self, processor: ProcessorId, w: u32, h: u32) {
        let (Some(win), Some(c)) = (self.open.get_mut(&processor), self.conn.as_ref()) else {
            return;
        };
        let (w, h) = (w.max(1), h.max(1));
        win.size = (w, h + win.strip);
        win.asked = (win.size, Instant::now());
        win.want = h;
        let whole = ConfigureWindowAux::new().width(w).height(win.size.1);
        let _ = c.conn.configure_window(win.id, &whole);
        fit(c, win);
        let _ = c.conn.flush();
    }

    /// Keep the top `high` pixels of `processor`'s window for a strip. The
    /// plugin keeps the size it has: the window grows or shrinks around it.
    pub fn strip(&mut self, processor: ProcessorId, high: u32) {
        let (Some(win), Some(c)) = (self.open.get_mut(&processor), self.conn.as_ref()) else {
            return;
        };
        let high = if c.paint.is_some() { high } else { 0 };
        if win.strip == high {
            return;
        }
        win.keep_strip(high, Instant::now());
        let (w, h) = win.size;
        let whole = ConfigureWindowAux::new().width(w).height(h);
        let _ = c.conn.configure_window(win.id, &whole);
        fit(c, win);
        let _ = c.conn.flush();
    }

    /// How wide `processor`'s window is and how much of it is strip, in
    /// pixels, if it is on screen.
    pub fn strip_size(&self, processor: ProcessorId) -> Option<(u32, u32)> {
        let win = self.open.get(&processor).filter(|w| w.mapped)?;
        Some((win.size.0, win.strip))
    }

    /// How high the plugin in `processor`'s window asked to be, and how high the
    /// screen is.
    pub fn heights(&self, processor: ProcessorId) -> Option<(u32, u32)> {
        let win = self.open.get(&processor)?;
        Some((win.want, win.screen))
    }

    /// The windows on screen.
    pub fn visible(&self) -> Vec<ProcessorId> {
        let on = self.open.iter().filter(|(_, w)| w.mapped);
        on.map(|(p, _)| *p).collect()
    }

    /// What happened on `processor`'s strip since the last time. Filled in by
    /// [`closed_by_user`](Self::closed_by_user).
    pub fn touches(&mut self, processor: ProcessorId) -> Vec<Touch> {
        let mut mine = Vec::new();
        self.touched.retain(|(p, touch)| {
            if *p == processor {
                mine.push(*touch);
            }
            *p != processor
        });
        mine
    }

    /// Put pixels on `processor`'s strip, this far from its left and its top, in
    /// rows of `width`: blue, green, red and a spare byte each.
    pub fn paint(&mut self, processor: ProcessorId, at: (u32, u32), width: u32, pixels: &[u8]) {
        let (Some(win), Some(c)) = (self.open.get(&processor), self.conn.as_ref()) else {
            return;
        };
        let Some((gc, depth)) = c.paint else { return };
        let row = width as usize * 4;
        if row == 0 {
            return;
        }
        // As many rows as the server takes in one go.
        let most = c.conn.maximum_request_bytes().saturating_sub(64) / row;
        for (i, some) in pixels.chunks(most.clamp(1, 1024) * row).enumerate() {
            let down = at.1 as usize + i * most.clamp(1, 1024);
            let _ = c.conn.put_image(
                ImageFormat::Z_PIXMAP,
                win.id,
                gc,
                width as u16,
                (some.len() / row) as u16,
                at.0 as i16,
                down as i16,
                0,
                depth,
                some,
            );
        }
        let _ = c.conn.flush();
    }

    /// Take `processor`'s window off screen, keeping it (and the editor inside
    /// it) alive for a cheap reopen.
    pub fn hide(&mut self, processor: ProcessorId) {
        let (Some(win), Some(c)) = (self.open.get_mut(&processor), self.conn.as_ref()) else {
            return;
        };
        if win.mapped {
            let _ = c.conn.unmap_window(win.id);
            let _ = c.conn.flush();
            win.mapped = false;
        }
    }

    /// Destroy every window. The app's teardown, after every editor inside them
    /// has been closed.
    pub fn close_all(&mut self) {
        let ids: Vec<ProcessorId> = self.open.keys().copied().collect();
        for id in ids {
            self.close(id);
        }
    }

    /// Destroy `processor`'s window for good.
    ///
    /// **The editor inside it must already be closed.** A plugin whose parent
    /// window disappears under it is a use-after-free inside somebody else's
    /// toolkit, which is why the app closes the editor first, always.
    pub fn close(&mut self, processor: ProcessorId) {
        let (Some(win), Some(c)) = (self.open.remove(&processor), self.conn.as_ref()) else {
            return;
        };
        let _ = c.conn.destroy_window(win.id);
        let _ = c.conn.flush();
    }

    /// Whether `processor` has a window at all — mapped or kept.
    pub fn has(&self, processor: ProcessorId) -> bool {
        self.open.contains_key(&processor)
    }

    /// Whether anything is on screen, which is what decides whether the app has
    /// to keep repainting to pump the editors.
    pub fn any_visible(&self) -> bool {
        self.open.values().any(|w| w.mapped)
    }

    /// Windows the user just closed, and windows that were taken away.
    ///
    /// Drains the X event queue, so it must be called every frame — an
    /// unread queue is a window that stops responding. Events for windows we no
    /// longer have are ignored rather than being an error: a destroy we asked
    /// for produces some.
    pub fn closed_by_user(&mut self) -> Vec<Shut> {
        let Some(c) = self.conn.as_ref() else {
            return Vec::new();
        };
        let mut heard = Vec::new();
        while let Ok(Some(event)) = c.conn.poll_for_event() {
            if let Some(says) = says(&event, c.wm_protocols, c.wm_delete) {
                heard.push(says);
            }
            if let Event::ConfigureNotify(now) = &event {
                // The user, or the window manager, has made it another size.
                let win = self.open.values_mut().find(|w| w.id == now.window);
                let size = (u32::from(now.width), u32::from(now.height));
                if let Some(win) = win.filter(|w| w.size != size) {
                    win.size = size;
                    fit(c, win);
                    let _ = c.conn.flush();
                }
            }
            if let Some((window, touch)) = touch(&event) {
                let on = self.open.iter().find(|(_, w)| w.id == window);
                if let Some((processor, _)) = on.filter(|(_, w)| w.strip > 0) {
                    self.touched.push((*processor, touch));
                }
            }
        }
        shut(&mut self.open, heard)
    }

    /// Keep every editor window above other windows, or stop.
    ///
    /// The app's main window is a Wayland surface and these are XWayland
    /// windows, so one cannot be made the other's transient. What the window
    /// manager does honour across the two is "above", so the app asks for it
    /// while Applause is the app in use and withdraws it when another app is:
    /// the editors then behave as if they belonged to the main window.
    pub fn keep_above(&mut self, on: bool) {
        if self.above == on {
            return;
        }
        self.above = on;
        let Some(c) = self.conn.as_ref() else {
            return;
        };
        for win in self.open.values().filter(|w| w.mapped) {
            // `_NET_WM_STATE` client message: 1 adds, 0 removes; source 1 is
            // an application.
            let message = ClientMessageEvent::new(
                32,
                win.id,
                c.net_wm_state,
                [u32::from(on), c.net_wm_state_above, 0, 1, 0],
            );
            let _ = c.conn.send_event(
                false,
                c.root,
                EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT,
                message,
            );
        }
        let _ = c.conn.flush();
    }

    /// Which of these windows is the one the window manager says is active,
    /// if one is — the user is working in that plugin's editor. A round trip,
    /// so the caller asks a few times a second rather than every frame.
    pub fn active(&self) -> Option<ProcessorId> {
        let c = self.conn.as_ref()?;
        let Ok(reply) = c
            .conn
            .get_property(false, c.root, c.net_active, AtomEnum::WINDOW, 0, 1)
            .map_err(err)
            .and_then(|r| r.reply().map_err(err))
        else {
            return None;
        };
        let active = reply.value32().and_then(|mut v| v.next())?;
        let mut open = self.open.iter();
        open.find(|(_, w)| w.id == active).map(|(p, _)| *p)
    }

    /// Whether the window manager has `processor`'s window above others —
    /// read back from the window, which is the manager's answer rather than
    /// our request.
    pub fn is_above(&self, processor: ProcessorId) -> Option<bool> {
        let (win, c) = (self.open.get(&processor)?, self.conn.as_ref()?);
        let reply = c
            .conn
            .get_property(false, win.id, c.net_wm_state, AtomEnum::ATOM, 0, 32)
            .ok()?
            .reply()
            .ok()?;
        Some(
            reply
                .value32()
                .is_some_and(|mut v| v.any(|a| a == c.net_wm_state_above)),
        )
    }

    /// The connection, opened on first use.
    fn connect(&mut self) -> Result<&Conn, String> {
        if self.conn.is_none() {
            self.conn = Some(Conn::open()?);
        }
        Ok(self.conn.as_ref().expect("just opened"))
    }
}

impl Conn {
    /// How high the screen is, or all of them together.
    fn screen(&self) -> u32 {
        let asked = self.conn.get_geometry(self.root).map_err(err);
        let told = asked.and_then(|r| r.reply().map_err(err));
        told.map_or(u32::MAX, |g| u32::from(g.height))
    }

    fn open() -> Result<Self, String> {
        let (conn, screen) =
            x11rb::connect(None).map_err(|e| format!("no X11 display for a plugin window: {e}"))?;
        let setup = conn.setup().roots[screen].clone();
        let paint = painter(&conn, &setup);
        let atom = |name: &str| -> Result<u32, String> {
            conn.intern_atom(false, name.as_bytes())
                .map_err(err)?
                .reply()
                .map_err(err)
                .map(|r| r.atom)
        };
        let wm_protocols = atom("WM_PROTOCOLS")?;
        let wm_delete = atom("WM_DELETE_WINDOW")?;
        let utf8 = atom("UTF8_STRING")?;
        let net_wm_name = atom("_NET_WM_NAME")?;
        let net_active = atom("_NET_ACTIVE_WINDOW")?;
        let net_wm_state = atom("_NET_WM_STATE")?;
        let net_wm_state_above = atom("_NET_WM_STATE_ABOVE")?;
        Ok(Self {
            conn,
            root: setup.root,
            visual: setup.root_visual,
            wm_protocols,
            wm_delete,
            utf8,
            net_wm_name,
            net_active,
            net_wm_state,
            net_wm_state_above,
            paint,
        })
    }
}

/// What strips are drawn with, where a pixel is what [`Windows::paint`] says.
fn painter(conn: &RustConnection, screen: &Screen) -> Option<(u32, u8)> {
    let setup = conn.setup();
    let visuals = screen.allowed_depths.iter().flat_map(|d| &d.visuals);
    let visual = visuals
        .into_iter()
        .find(|v| v.visual_id == screen.root_visual)?;
    let bytes = setup.pixmap_formats.iter();
    let bytes = bytes.into_iter().find(|f| f.depth == screen.root_depth)?;
    let usual = (visual.red_mask, visual.green_mask, visual.blue_mask)
        == (0x00ff_0000, 0x0000_ff00, 0x0000_00ff)
        && bytes.bits_per_pixel == 32
        && setup.image_byte_order == ImageOrder::LSB_FIRST;
    if !usual {
        return None;
    }
    let gc = conn.generate_id().ok()?;
    let plain = CreateGCAux::new().graphics_exposures(0);
    conn.create_gc(gc, screen.root, &plain).ok()?;
    Some((gc, screen.root_depth))
}

/// Put the plugin's window where the strip ends, as big as what is left.
fn fit(c: &Conn, win: &Win) {
    let (w, h) = win.size;
    let _ = c.conn.configure_window(
        win.inner,
        &ConfigureWindowAux::new()
            .x(0)
            .y(win.strip as i32)
            .width(w.max(1))
            .height(h.saturating_sub(win.strip).max(1)),
    );
}

/// What an event is to a strip, and in which window.
fn touch(event: &Event) -> Option<(u32, Touch)> {
    let at = |x: i16, y: i16| (f32::from(x) + 0.5, f32::from(y) + 0.5);
    match event {
        Event::MotionNotify(m) => {
            let (x, y) = at(m.event_x, m.event_y);
            Some((m.event, Touch::Moved(x, y)))
        }
        Event::ButtonPress(b) => {
            let (x, y) = at(b.event_x, b.event_y);
            let what = match b.detail {
                1 => Touch::Button(x, y, true),
                4 => Touch::Wheel(0.0, 1.0),
                5 => Touch::Wheel(0.0, -1.0),
                6 => Touch::Wheel(1.0, 0.0),
                7 => Touch::Wheel(-1.0, 0.0),
                _ => return None,
            };
            Some((b.event, what))
        }
        Event::ButtonRelease(b) if b.detail == 1 => {
            let (x, y) = at(b.event_x, b.event_y);
            Some((b.event, Touch::Button(x, y, false)))
        }
        // Not when it is our own press that took the pointer.
        Event::LeaveNotify(l) if l.mode == NotifyMode::NORMAL => Some((l.event, Touch::Left)),
        Event::Expose(e) => Some((e.window, Touch::Exposed)),
        _ => None,
    }
}

/// Bring a window to the front and give it the keyboard.
///
/// **A raise cannot do this on a Wayland desktop.** `ConfigureWindow(Above)`
/// orders a window within the *X11* stack, and the DAW is not in it: the
/// app is a Wayland surface and the editor an XWayland one, so the only stack
/// they share is the compositor's. Ordering there is the window manager's to
/// do, and the way to ask is the EWMH `_NET_ACTIVE_WINDOW` message.
///
/// A window **mapped for the first time** usually arrives in front without
/// being asked, so what this buys is the **re-show**: the window already
/// exists, is buried behind the DAW, and "open the editor" means "bring me
/// that one".
///
/// The source indication is **2, "a pager"**, deliberately. Source 1 means "an
/// application, on this user event", and a window manager may refuse it unless
/// the application can prove recent user input by an X timestamp — which this
/// app cannot, because its input arrives over Wayland. So we ask the way a
/// pager asks and let the WM decide.
///
/// Both requests are best-effort: a window manager may ignore either, and this
/// is not a failure worth reporting to anybody.
/// "Above" on a window not yet mapped: set as a property, which the window
/// manager reads when it maps it. (A client message is for a mapped one.)
fn initial_above(c: &Conn, id: u32) {
    let _ = c.conn.change_property32(
        PropMode::REPLACE,
        id,
        c.net_wm_state,
        AtomEnum::ATOM,
        &[c.net_wm_state_above],
    );
}

fn present(c: &Conn, id: u32) {
    let _ = c
        .conn
        .configure_window(id, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
    let message = ClientMessageEvent::new(32, id, c.net_active, [2, x11rb::CURRENT_TIME, 0, 0, 0]);
    let _ = c.conn.send_event(
        false,
        c.root,
        EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT,
        message,
    );
}

/// What one X event says about a window we lent out, if anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Says {
    /// The close button: put it away and keep the editor in it.
    Close(u32),
    /// The window is not there any more — the window manager killed it, or the
    /// X server went away under it.
    Gone(u32),
}

impl Says {
    fn window(self) -> u32 {
        match self {
            Says::Close(w) | Says::Gone(w) => w,
        }
    }
}

/// Turn what the server said into what the app has to do about it, and forget
/// the windows that no longer exist.
///
/// The forgetting matters: a destroyed id must never be touched again, because
/// the server is free to hand the same number to somebody else's window.
///
/// Windows we no longer have are ignored rather than being an error: the
/// destroy *we* asked for arrives here too, a moment after we forgot the
/// window.
fn shut(open: &mut BTreeMap<ProcessorId, Win>, heard: Vec<Says>) -> Vec<Shut> {
    let mut out = Vec::new();
    for says in heard {
        let Some((&processor, _)) = open.iter().find(|(_, w)| w.id == says.window()) else {
            continue;
        };
        let gone = matches!(says, Says::Gone(_));
        if gone {
            open.remove(&processor);
        }
        out.push(Shut { processor, gone });
    }
    out
}

/// Decode one event. A free function, and the only part of this module a test
/// without an X server can reach — everything else here *is* the X server.
fn says(event: &Event, wm_protocols: u32, wm_delete: u32) -> Option<Says> {
    match event {
        // The close button, which is a message and not a window operation: we
        // asked for `WM_DELETE_WINDOW` so the window manager would ask us
        // instead of killing the client, which is the whole DAW.
        Event::ClientMessage(m) => {
            let asked =
                m.format == 32 && m.type_ == wm_protocols && m.data.as_data32()[0] == wm_delete;
            asked.then_some(Says::Close(m.window))
        }
        // Somebody destroyed it without asking. Rare, but otherwise we would go
        // on using an id the server may have reused.
        Event::DestroyNotify(d) => Some(Says::Gone(d.window)),
        _ => None,
    }
}

impl Drop for Windows {
    /// The windows go when the app does. Their editors are closed first — the
    /// app's exit path does that — so by here these are empty frames.
    fn drop(&mut self) {
        let Some(c) = self.conn.as_ref() else { return };
        for win in self.open.values() {
            let _ = c.conn.destroy_window(win.id);
        }
        let _ = c.conn.flush();
    }
}

/// Every X11 failure reads the same way to a user: the window did not happen,
/// and here is what the server said.
fn err(e: impl std::fmt::Display) -> String {
    format!("X11: {e}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use x11rb::protocol::xproto::{DestroyNotifyEvent, ExposeEvent};

    fn win(id: u32) -> Win {
        Win {
            id,
            inner: id + 1,
            strip: 0,
            size: (100, 100),
            asked: ((100, 100), Instant::now()),
            want: 100,
            screen: 1000,
            mapped: true,
        }
    }

    /// The window manager answers a window that was just put on the screen with
    /// the sizes it had before, and a strip that changes just then must not make
    /// one of those the size it is to have.
    #[test]
    fn a_strip_goes_by_what_was_asked_for_until_it_has_had_time_to_happen() {
        let (mut w, start) = (win(1), Instant::now());
        w.asked = ((800, 600), start);
        w.keep_strip(50, start);
        assert_eq!(w.size, (800, 650));
        w.size = (100, 100); // heard, and old
        w.keep_strip(20, start + SETTLES / 2);
        assert_eq!(w.size, (800, 620));
        w.size = (700, 500); // the user's own
        w.keep_strip(30, start + SETTLES * 2);
        assert_eq!(w.size, (700, 510));
    }

    const PROTOCOLS: u32 = 300;
    const DELETE: u32 = 301;

    fn message(window: u32, type_: u32, first: u32) -> Event {
        Event::ClientMessage(ClientMessageEvent::new(
            32,
            window,
            type_,
            [first, 0, 0, 0, 0],
        ))
    }

    #[test]
    fn the_close_button_is_a_close() {
        assert_eq!(
            says(&message(7, PROTOCOLS, DELETE), PROTOCOLS, DELETE),
            Some(Says::Close(7))
        );
    }

    /// `WM_PROTOCOLS` carries more than one protocol — `_NET_WM_PING` is the
    /// common other one, and answering it as a close would shut the editor
    /// every time the window manager checked we were alive.
    #[test]
    fn another_protocol_in_the_same_message_is_not_a_close() {
        assert_eq!(says(&message(7, PROTOCOLS, 999), PROTOCOLS, DELETE), None);
    }

    #[test]
    fn a_message_of_another_type_is_not_a_close() {
        assert_eq!(says(&message(7, 555, DELETE), PROTOCOLS, DELETE), None);
    }

    /// The format is part of the contract: 32-bit data is what the atom in slot
    /// zero is read out of, so an 8-bit message is not this message at all.
    #[test]
    fn a_message_in_the_wrong_format_is_not_a_close() {
        let Event::ClientMessage(mut m) = message(7, PROTOCOLS, DELETE) else {
            unreachable!()
        };
        m.format = 8;
        assert_eq!(says(&Event::ClientMessage(m), PROTOCOLS, DELETE), None);
    }

    #[test]
    fn a_destroyed_window_is_gone_rather_than_closed() {
        let event = Event::DestroyNotify(DestroyNotifyEvent {
            response_type: 17,
            sequence: 0,
            event: 4,
            window: 7,
        });
        assert_eq!(says(&event, PROTOCOLS, DELETE), Some(Says::Gone(7)));
    }

    /// A window that is destroyed reports the *destroyed* window, not the one
    /// that was watching it. They differ for exactly the case that matters: our
    /// frame hears about its own plugin's child going away.
    #[test]
    fn a_destroy_names_the_window_that_died() {
        let event = Event::DestroyNotify(DestroyNotifyEvent {
            response_type: 17,
            sequence: 0,
            event: 4,
            window: 9,
        });
        assert_eq!(says(&event, PROTOCOLS, DELETE).map(Says::window), Some(9));
    }

    #[test]
    fn everything_else_says_nothing() {
        let event = Event::Expose(ExposeEvent {
            response_type: 12,
            sequence: 0,
            window: 7,
            x: 0,
            y: 0,
            width: 1,
            height: 1,
            count: 0,
        });
        assert_eq!(says(&event, PROTOCOLS, DELETE), None);
    }

    /// One window closed by its button, one taken away, and one event for a
    /// window this app does not have. The third is not an error: our own
    /// `destroy_window` produces one, a moment after we forgot the window.
    #[test]
    fn a_destroyed_window_is_forgotten_and_a_closed_one_is_kept() {
        let a = ProcessorId(1);
        let b = ProcessorId(2);
        let mut open = BTreeMap::from([(a, win(10)), (b, win(20))]);

        let out = shut(
            &mut open,
            vec![Says::Close(10), Says::Gone(20), Says::Close(999)],
        );

        assert_eq!(
            out,
            vec![
                Shut {
                    processor: a,
                    gone: false
                },
                Shut {
                    processor: b,
                    gone: true
                }
            ]
        );
        assert!(
            open.contains_key(&a),
            "a window that was closed is kept, to be shown again"
        );
        assert!(
            !open.contains_key(&b),
            "a window that is gone must never be touched again"
        );
    }
}
