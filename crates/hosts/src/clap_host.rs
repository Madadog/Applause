//! Real CLAP hosting via `clack` — implementing the same [`Plugin`] trait the
//! built-ins do, so the mixer hosts either transparently.
//!
//! Thread split (verified against real plugins):
//!   * `PluginInstance` is `!Send` → it stays on the UI thread, parked in a
//!     [`ClapHandle`] and kept alive for the plugin's lifetime.
//!   * the audio processor IS `Send` → it lives inside `ClapPlugin` (a
//!     `Box<dyn Plugin>`) handed to the engine inside a program update.
//!
//! So [`instantiate`] runs on the UI thread and returns *both*: the boxed
//! `Plugin` for the engine, and the handle for the UI to keep.
use std::ffi::CString;
use std::path::{Path, PathBuf};

use std::os::fd::RawFd;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use clack_extensions::audio_ports::{AudioPortInfoBuffer, PluginAudioPorts};
use clack_extensions::gui::{
    GuiApiType, GuiConfiguration, GuiSize, HostGui, HostGuiImpl, PluginGui, Window as GuiWindow,
};
use clack_extensions::latency::{HostLatency, HostLatencyImpl, PluginLatency};
use clack_extensions::note_name::{NoteNameBuffer, PluginNoteName};
use clack_extensions::note_ports::{NoteDialect, NotePortInfoBuffer, PluginNotePorts};
use clack_extensions::params::{
    HostParams, HostParamsImplMainThread, HostParamsImplShared, ParamClearFlags, ParamInfoBuffer,
    ParamInfoFlags, ParamRescanFlags, PluginParams,
};
use clack_extensions::posix_fd::{FdFlags, HostPosixFd, HostPosixFdImpl, PluginPosixFd};
use clack_extensions::state::PluginState;
use clack_extensions::timer::{HostTimer, HostTimerImpl, PluginTimer, TimerId};
use clack_host::events::event_types::{
    MidiEvent, NoteExpressionEvent, NoteExpressionType, NoteOffEvent, NoteOnEvent, ParamValueEvent,
};
use clack_host::events::Match;
use clack_host::prelude::*;
use clack_host::utils::{ClapId, Cookie};

use crate::clap_ports::Ports;
use crate::ending::{gone, Half, Home, Remains};
use crate::held::{seven, Held};
use crate::song::{clap_transport, Told};
use applause_plugin::{NoteEvent, NoteExpr, Out, Outs, ParamInfo, Plugin, PluginKind, SongPosition};

// --- host boilerplate ------------------------------------------------------
//
// Part B (the plugin's own GUI) makes the host non-trivial: a plugin GUI runs
// its own event loop and asks the host to drive it via the `clap.timer-support`
// and `clap.posix-fd-support` extensions (register/modify/unregister callbacks
// the plugin calls during `gui.create`/`show`), plus `clap.gui` host callbacks
// (`closed`, `request_resize`, …). So `ApplauseShared`/`ApplauseMainThread` now
// carry a small reactor of registered timers + fds, which the session pumps every
// frame (see [`ClapHandle::pump_gui`]). All of this is main-thread —
// the parked `!Send` handle — and never touches the audio thread.

/// A timer the plugin registered through `clap.timer-support`. The host assigns
/// the id and remembers the requested period; the pump fires `on_timer` once a
/// period has elapsed.
#[derive(Clone, Copy)]
struct HostTimerEntry {
    id: TimerId,
    period: Duration,
    last: Instant,
}

/// The host's GUI reactor, stored in `ApplauseShared` behind a `Mutex` (a
/// `SharedHandler` must be `Send + Sync`). It is only ever touched on the main
/// thread (plugin callbacks run there, and so does the pump), so the mutex is
/// uncontended — it exists purely to satisfy `Sync`.
#[derive(Default)]
struct GuiReactor {
    timers: Vec<HostTimerEntry>,
    next_timer: u32,
    /// fds the plugin asked us to watch, with the event set it cares about.
    fds: Vec<(RawFd, FdFlags)>,
    /// set when the plugin reports its floating window was closed by the user.
    closed: bool,
    /// Last size an *embedded* plugin asked the host to resize its parent window
    /// to (`clap.gui` `request_resize`). The windowing layer drains this each pump
    /// and resizes the host window to match. `None` for floating windows (which
    /// own their own size) or when there is no pending request.
    requested_resize: Option<GuiSize>,
}

struct ApplauseShared {
    reactor: Mutex<GuiReactor>,
    /// The plugin asked for `on_main_thread` (from any thread); the next pump
    /// calls it.
    callback: std::sync::atomic::AtomicBool,
    /// The plugin says its values changed wholesale, or its latency: see
    /// [`crate::GuiTick`].
    stale: std::sync::atomic::AtomicBool,
    late: std::sync::atomic::AtomicBool,
}

impl ApplauseShared {
    fn new() -> Self {
        Self {
            reactor: Mutex::new(GuiReactor::default()),
            callback: std::sync::atomic::AtomicBool::new(false),
            stale: std::sync::atomic::AtomicBool::new(false),
            late: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

impl<'a> SharedHandler<'a> for ApplauseShared {
    /// Most ask for one because their latency is about to be another. That is
    /// looked up; the plugin goes on as it is, since to start it again it would
    /// have to be taken from the engine, and fall silent, in the middle of a
    /// turn of a knob. One that will not change without keeps the latency it
    /// has, which is then still what it says.
    fn request_restart(&self) {
        self.late.store(true, std::sync::atomic::Ordering::Release);
    }
    fn request_process(&self) {}
    /// Answered on the next pump, on the main thread, as the spec asks. JUCE
    /// plugins defer work there; ignored, it never ran.
    fn request_callback(&self) {
        self.callback
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

// `clap.gui` host side: the plugin notifies us of window events. For a floating
// window we mainly care about `closed`. For an embedded window the plugin may ask
// the host to resize its parent (`request_resize`); we record the request so the
// windowing layer can resize the host window on its next pump.
impl HostGuiImpl for ApplauseShared {
    fn resize_hints_changed(&self) {}
    fn request_resize(&self, new_size: GuiSize) -> Result<(), HostError> {
        // Embedded window: record the request; the host's windowing layer will
        // resize the parent window to match (see `ClapHandle::take_requested_resize`).
        // For a floating window nothing watches this, so it's a harmless no-op.
        if let Ok(mut r) = self.reactor.lock() {
            r.requested_resize = Some(new_size);
        }
        Ok(())
    }
    fn request_show(&self) -> Result<(), HostError> {
        Ok(())
    }
    fn request_hide(&self) -> Result<(), HostError> {
        Ok(())
    }
    fn closed(&self, _was_destroyed: bool) {
        if let Ok(mut r) = self.reactor.lock() {
            r.closed = true;
        }
    }
}

/// The main-thread host data: a borrow of the shared reactor. `clap.timer` and
/// `clap.posix-fd` registration callbacks are main-thread, so they live here and
/// mutate the reactor through the shared borrow.
struct ApplauseMainThread<'a> {
    shared: &'a ApplauseShared,
}

impl<'a> MainThreadHandler<'a> for ApplauseMainThread<'a> {}

impl HostLatencyImpl for ApplauseMainThread<'_> {
    fn changed(&mut self) {
        let late = &self.shared.late;
        late.store(true, std::sync::atomic::Ordering::Release);
    }
}

impl HostParamsImplShared for ApplauseShared {
    /// It is given a block all the time, and that is where it can say.
    fn request_flush(&self) {}
}

impl HostParamsImplMainThread for ApplauseMainThread<'_> {
    fn rescan(&mut self, flags: ParamRescanFlags) {
        if flags.intersects(ParamRescanFlags::VALUES | ParamRescanFlags::ALL) {
            let stale = &self.shared.stale;
            stale.store(true, std::sync::atomic::Ordering::Release);
        }
    }
    fn clear(&mut self, _: ClapId, _: ParamClearFlags) {}
}

impl HostTimerImpl for ApplauseMainThread<'_> {
    fn register_timer(&mut self, period_ms: u32) -> Result<TimerId, HostError> {
        let mut r = self
            .shared
            .reactor
            .lock()
            .map_err(|_| HostError::Message("reactor poisoned"))?;
        let id = TimerId(r.next_timer);
        r.next_timer += 1;
        // Clamp to a sane floor so a 0 ms period can't spin the pump.
        let period = Duration::from_millis(period_ms.max(8) as u64);
        r.timers.push(HostTimerEntry {
            id,
            period,
            last: Instant::now(),
        });
        Ok(id)
    }
    fn unregister_timer(&mut self, timer_id: TimerId) -> Result<(), HostError> {
        let mut r = self
            .shared
            .reactor
            .lock()
            .map_err(|_| HostError::Message("reactor poisoned"))?;
        r.timers.retain(|t| t.id != timer_id);
        Ok(())
    }
}

impl HostPosixFdImpl for ApplauseMainThread<'_> {
    fn register_fd(&mut self, fd: RawFd, flags: FdFlags) -> Result<(), HostError> {
        let mut r = self
            .shared
            .reactor
            .lock()
            .map_err(|_| HostError::Message("reactor poisoned"))?;
        r.fds.retain(|(f, _)| *f != fd);
        r.fds.push((fd, flags));
        Ok(())
    }
    fn modify_fd(&mut self, fd: RawFd, flags: FdFlags) -> Result<(), HostError> {
        let mut r = self
            .shared
            .reactor
            .lock()
            .map_err(|_| HostError::Message("reactor poisoned"))?;
        if let Some(e) = r.fds.iter_mut().find(|(f, _)| *f == fd) {
            e.1 = flags;
        } else {
            r.fds.push((fd, flags));
        }
        Ok(())
    }
    fn unregister_fd(&mut self, fd: RawFd) -> Result<(), HostError> {
        let mut r = self
            .shared
            .reactor
            .lock()
            .map_err(|_| HostError::Message("reactor poisoned"))?;
        r.fds.retain(|(f, _)| *f != fd);
        Ok(())
    }
}

struct ApplauseHost;

impl HostHandlers for ApplauseHost {
    type Shared<'a> = ApplauseShared;
    type MainThread<'a> = ApplauseMainThread<'a>;
    type AudioProcessor<'a> = ();

    fn declare_extensions(builder: &mut HostExtensions<Self>, _shared: &Self::Shared<'_>) {
        // Host-side extensions the plugin GUI needs to drive its event loop.
        builder
            .register::<HostGui>()
            .register::<HostLatency>()
            .register::<HostParams>()
            .register::<HostTimer>()
            .register::<HostPosixFd>();
    }
}

// --- discovery -------------------------------------------------------------

// The offer/park types are format-independent and live in `host.rs` now that
// several formats share them; re-exported here so existing imports keep working.
pub use crate::{builtins, Instantiated, PluginDesc, PluginHandle, PluginKey};

/// Where CLAP plugins are installed, as the standard has it (`clap/entry.h`):
/// every directory in `CLAP_PATH`, then `~/.clap` and `/usr/lib/clap` — plus
/// the two places a distribution or a `make install` puts them instead.
///
/// It was `~/.clap` alone, which is where the plugins on the machine this was
/// written on happen to be; a CLAP installed from a package went unseen.
fn clap_roots(var: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    const STANDARD: &str = "~/.clap:/usr/lib/clap:/usr/lib64/clap:/usr/local/lib/clap";
    let mut roots = crate::search_path::directories(&var("CLAP_PATH").unwrap_or_default(), var);
    roots.extend(crate::search_path::directories(STANDARD, var));
    roots
}

fn collect_clap_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_clap = path
            .extension()
            .map(|e| e.eq_ignore_ascii_case("clap"))
            .unwrap_or(false);
        if path.is_dir() {
            collect_clap_files(&path, out);
        } else if is_clap {
            out.push(path);
        }
    }
}

/// Every `.clap` bundle under the install roots ([`clap_roots`]), **without
/// loading any of them**.
///
/// A directory walk and nothing else: no `dlopen`, no plugin init code, no way
/// for a third party to crash the caller. That is the whole point — it is what
/// lets `applause-scan` build the list of things to probe in *this* process and
/// probe them in another one, so the bundle that segfaults is a line in a cache
/// file instead of a dead DAW.
pub fn clap_bundles() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for root in clap_roots(&crate::search_path::env) {
        collect_clap_files(&root, &mut files);
    }
    files.sort();
    files.dedup();
    files
}

/// Every installed CLAP plugin. This `dlopen`s each bundle (running its
/// init code — some plugins spin up graphics), so callers should do it lazily,
/// off the renderer's startup path.
pub fn scan_clap() -> Vec<PluginDesc> {
    let mut out = Vec::new();
    for f in clap_bundles() {
        out.extend(scan_clap_bundle(&f));
    }
    out
}

/// Built-ins + all CLAP plugins (used by tests; the frontend scans lazily).
pub fn scan() -> Vec<PluginDesc> {
    let mut out = builtins();
    out.extend(scan_clap());
    out
}

/// Load one bundle and list its plugins. A bundle that *panics* on load is
/// skipped — but a plugin that `abort()`s or segfaults takes the process with
/// it, which is why the caller that matters (`applause-scan`) runs this one
/// bundle at a time in a child process and treats the death as the answer.
pub fn scan_clap_bundle(path: &Path) -> Vec<PluginDesc> {
    let path = path.to_path_buf();
    std::panic::catch_unwind(move || {
        // SAFETY: loading a native plugin is inherently unsafe; trusted dir.
        let entry = match unsafe { PluginEntry::load(&path) } {
            Ok(e) => e,
            Err(_) => return Vec::new(),
        };
        let Some(factory) = entry.get_plugin_factory() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for desc in factory.plugin_descriptors() {
            let id = match desc.id() {
                Some(c) => c.to_string_lossy().into_owned(),
                None => continue,
            };
            let name = desc
                .name()
                .map(|c| c.to_string_lossy().into_owned())
                .unwrap_or_else(|| id.clone());
            let vendor = desc
                .vendor()
                .map(|c| c.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut instrument = false;
            for feat in desc.features() {
                if feat.to_bytes() == b"instrument" {
                    instrument = true;
                }
            }
            found.push(PluginDesc {
                key: PluginKey::Clap {
                    bundle: path.clone(),
                    id,
                },
                name,
                vendor,
                kind: if instrument {
                    PluginKind::Instrument
                } else {
                    PluginKind::Effect
                },
            });
        }
        found
    })
    .unwrap_or_default()
}

// --- instantiation ---------------------------------------------------------

/// The negotiated GUI state while a plugin's GUI is **created** (its `clap.gui`
/// resources are allocated). The chosen API type is always one of the `'static`
/// standard constants. `floating` records which path created it: a plugin-owned
/// top-level window (Cardinal) vs an embedded child of a host-provided parent
/// (Surge XT, Six Sines, …).
///
/// `visible` distinguishes *created-and-shown* from *created-but-hidden*. An
/// embedded GUI uses **hide-and-reuse**: when the user closes its host window we
/// `gui.hide()` (set `visible = false`) but keep the GUI created and the host
/// window alive, so a reopen is a cheap `gui.show()` into the SAME window, with
/// the editor as it was left ([`ClapHandle::hide_gui`]/[`ClapHandle::show_gui`]).
/// Floating GUIs never hide (the plugin owns the window); they are always
/// `visible` until destroyed.
#[derive(Clone, Copy)]
struct GuiOpen {
    floating: bool,
    visible: bool,
}

/// The GUI configuration `negotiate_gui` chose for a plugin: the windowing API
/// and whether to open floating (plugin-owned window) or embedded (the host
/// provides a parent window the plugin draws into).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuiPlan {
    api: GuiApiType<'static>,
    /// `true` → floating (no host window needed); `false` → embedded (the caller
    /// must provide a parent window before [`ClapHandle::open_gui_embedded`]).
    pub floating: bool,
}

/// Pure floating-vs-embedded selection, factored out so it is headless-testable
/// (the windowing itself is not). Given the plugin's preferred config (from
/// `clap.gui` `get_preferred_api`, already mapped to a `'static` standard API) and
/// a capability probe `is_supported(api, floating)` (the plugin's
/// `is_api_supported`), choose a [`GuiPlan`]:
///
///   * Pick the API: the plugin's preferred standard API if it has one, else the
///     platform default (X11 on Linux). Wayland can't embed, so if the only usable
///     API is Wayland we still allow *floating* on it but report embedded as
///     unavailable.
///   * Prefer **floating** when `is_supported(api, true)` — the existing,
///     hardware-confirmed path (Cardinal owns its own window).
///   * Else fall back to **embedded** when `is_supported(api, false)` — the plugin
///     draws into a host-provided parent (Surge XT, Six Sines, …).
///   * If neither is supported on the chosen API, return an error describing it.
fn negotiate_gui(
    preferred: Option<GuiConfiguration<'static>>,
    mut is_supported: impl FnMut(GuiApiType<'static>, bool) -> bool,
) -> Result<GuiPlan, String> {
    let api = preferred
        .map(|c| c.api_type)
        .or_else(GuiApiType::default_for_current_platform)
        .ok_or("no usable GUI API for this platform")?;

    if is_supported(api, true) {
        return Ok(GuiPlan {
            api,
            floating: true,
        });
    }
    if api.supports_embedding() && is_supported(api, false) {
        return Ok(GuiPlan {
            api,
            floating: false,
        });
    }
    // Nothing on the chosen API. If that API was Wayland (no embedding) and the
    // plugin only embeds, say so clearly — embedding on Wayland is a follow-up.
    if api == GuiApiType::WAYLAND {
        return Err(
            "plugin only supports an embedded GUI, but the host window is Wayland \
             (embedding unsupported); run under X11/XWayland"
                .to_string(),
        );
    }
    Err(format!(
        "plugin supports neither a floating nor an embedded {api:?} GUI"
    ))
}

/// The `!Send` CLAP main-thread handle, parked on the UI thread for the
/// plugin's lifetime. Dropped, it goes the way of [`crate::ending`].
pub struct ClapHandle {
    /// There until the drop.
    remains: Option<ClapRemains>,
    home: Home,
    /// `Some` while the plugin's own GUI window is open (see [`Self::open_gui`]).
    gui: Option<GuiOpen>,
}

struct ClapRemains {
    instance: PluginInstance<ApplauseHost>,
    engine: Half,
}

// SAFETY: it is `!Send` because CLAP has a main thread. Between being sent and
// coming home it is only held, and asked whether the engine's half has gone.
unsafe impl Send for ClapRemains {}

impl Remains for ClapRemains {
    /// Then dropping the instance deactivates and destroys it. While there is an
    /// audio processor, clack would leave it be.
    fn alone(&mut self) -> bool {
        gone(&mut self.engine)
    }
}

impl Drop for ClapHandle {
    fn drop(&mut self) {
        self.close_gui();
        if let Some(remains) = self.remains.take() {
            self.home.send(Box::new(remains));
        }
    }
}

/// Instantiate `desc` for `sr`/`block` (off the audio thread). Kept as the
/// format-dispatching entry for existing callers; the dispatch itself now lives
/// in [`crate::instantiate_desc`] so every format shares it.
pub fn instantiate(desc: &PluginDesc, sr: f32, block: usize) -> Result<Instantiated, String> {
    crate::instantiate_desc(desc, sr, block)
}

/// Resolve a **CLAP** [`PluginRef`](applause_plugin::PluginRef) into a live
/// plugin. `Clap { bundle, id }` scans that one bundle for the matching plugin
/// (to recover its name + instrument/effect kind, which the host needs), then
/// instantiates it — returning the handle the caller must retain for the
/// plugin's lifetime (see [`ClapHandle`]). Non-CLAP refs belong to
/// [`crate::instantiate_plugin_ref`], the format dispatcher that calls this.
pub fn instantiate_plugin_ref(
    r: &applause_plugin::PluginRef,
    sr: f32,
    block: usize,
) -> Result<Instantiated, String> {
    use applause_plugin::PluginRef;
    match r {
        PluginRef::Clap { bundle, id } => {
            // Recover name + kind by scanning the bundle for this id.
            let desc = scan_clap_bundle(bundle)
                .into_iter()
                .find(|d| matches!(&d.key, PluginKey::Clap { id: bid, .. } if bid == id))
                .ok_or_else(|| format!("plugin id {id:?} not found in bundle {bundle:?}"))?;
            instantiate(&desc, sr, block)
        }
        other => crate::instantiate_plugin_ref(other, sr, block, false),
    }
}

struct PortLayout {
    /// The width of each audio port, main one first. An effect's second input is
    /// its side-chain.
    inputs: Vec<usize>,
    outputs: Vec<usize>,
    /// What the outputs are called.
    names: Vec<String>,
    note_clap: bool,
    note_midi: bool,
}

fn query_ports(instance: &mut PluginInstance<ApplauseHost>) -> PortLayout {
    let mut h = instance.plugin_handle();
    let mut names = Vec::new();
    let (inputs, outputs) = if let Some(ap) = h.get_extension::<PluginAudioPorts>() {
        let mut buf = AudioPortInfoBuffer::new();
        let mut widths = |input| {
            (0..ap.count(&mut h, input))
                .map(|k| {
                    let port = ap.get(&mut h, k, input, &mut buf);
                    if !input {
                        let name = port.as_ref().map(|p| String::from_utf8_lossy(p.name).into_owned());
                        names.push(name.unwrap_or_default());
                    }
                    port.map_or(2, |port| port.channel_count as usize)
                })
                .collect()
        };
        (widths(true), widths(false))
    } else {
        // By the spec it has none. Some have one and do not say.
        (Vec::new(), vec![2])
    };
    let (note_clap, note_midi) = if let Some(np) = h.get_extension::<PluginNotePorts>() {
        let mut buf = NotePortInfoBuffer::new();
        if np.count(&mut h, true) > 0 {
            np.get(&mut h, 0, true, &mut buf)
                .map(|i| {
                    (
                        i.supported_dialects.supports(NoteDialect::Clap),
                        i.supported_dialects.supports(NoteDialect::Midi),
                    )
                })
                .unwrap_or((false, false))
        } else {
            (false, false)
        }
    } else {
        (false, false)
    };
    PortLayout {
        inputs,
        outputs,
        names,
        note_clap,
        note_midi,
    }
}

/// Query the plugin's reported processing latency (samples) via `clap.latency`,
/// on the main thread, once it is active: before that it does not know the sample
/// rate. 0 if the extension is absent.
fn query_latency(instance: &mut PluginInstance<ApplauseHost>) -> u32 {
    let mut h = instance.plugin_handle();
    h.get_extension::<PluginLatency>()
        .map(|l| l.get(&mut h))
        .unwrap_or(0)
}

/// What the plugin wants to be handed with a move of each parameter, by id: for
/// most, where it keeps it. It should do without, and look the parameter up;
/// Odin 2 follows the nothing it was handed, and crashed at the first move.
fn query_cookies(instance: &mut PluginInstance<ApplauseHost>) -> Vec<(ClapId, Cookie)> {
    let mut h = instance.plugin_handle();
    let Some(params) = h.get_extension::<PluginParams>() else {
        return Vec::new();
    };
    let mut buf = ParamInfoBuffer::new();
    let mut out = Vec::new();
    for i in 0..params.count(&mut h) {
        if let Some(info) = params.get_info(&mut h, i, &mut buf) {
            out.push((info.id, info.cookie));
        }
    }
    out.sort_by_key(|(id, _)| id.get());
    out
}

pub(crate) fn instantiate_clap(
    bundle: &Path,
    id: &str,
    name: &str,
    kind: PluginKind,
    sr: f32,
    block: usize,
) -> Result<Instantiated, String> {
    // SAFETY: loading a native plugin is inherently unsafe; trusted dir.
    let entry =
        unsafe { PluginEntry::load(bundle) }.map_err(|e| format!("load {bundle:?}: {e}"))?;
    instantiate_entry(entry, bundle, id, name, kind, sr, block)
}

/// The same, of a bundle that is loaded.
fn instantiate_entry(
    entry: PluginEntry,
    bundle: &Path,
    id: &str,
    name: &str,
    kind: PluginKind,
    sr: f32,
    block: usize,
) -> Result<Instantiated, String> {
    // Leaked, like the library it stands for: a few bytes for each instance.
    let entry: &'static PluginEntry = Box::leak(Box::new(entry));
    let host_info = HostInfo::new(
        "Applause",
        "Applause Audio",
        "https://applause.audio",
        "0.1",
    )
    .map_err(|e| e.to_string())?;
    let cid = CString::new(id).map_err(|e| e.to_string())?;
    let clean = crate::clean::memory();
    let instance = PluginInstance::<ApplauseHost>::new(
        |_| ApplauseShared::new(),
        |shared| ApplauseMainThread { shared },
        entry,
        &cid,
        &host_info,
    );
    drop(clean);
    let mut instance = instance.map_err(|e| e.to_string())?;

    let layout = query_ports(&mut instance);
    let config = PluginAudioConfiguration {
        sample_rate: sr as f64,
        // Blocks are as long as the sound card asks for, up to `block`.
        min_frames_count: 1,
        max_frames_count: block as u32,
    };
    let stopped = instance
        .activate(|_, _| (), config)
        .map_err(|e| e.to_string())?;
    let latency = query_latency(&mut instance);
    let cookies = query_cookies(&mut instance);

    let use_midi = !layout.note_clap && layout.note_midi;

    let engine = Half::default();
    let clap = ClapPlugin {
        proc: Proc::Stopped(stopped),
        kind,
        name: name.to_string(),
        use_midi,
        inputs: Ports::new(layout.inputs, block),
        outputs: Ports::new(layout.outputs, block),
        outs: crate::outs_named(kind, layout.names.into_iter()),
        keyed: false,
        // Pre-allocate the event buffers so the audio thread never reallocates:
        // notes + params per block stay well under these capacities, and
        // `clear()` keeps the backing storage.
        in_events: EventBuffer::with_capacity(cookies.len() + PARAM_EVENT_CAPACITY + 1024),
        out_events: EventBuffer::with_capacity(cookies.len().max(256)),
        param_changes: Moves::for_params(&cookies),
        param_edits: Moves::for_params(&cookies),
        cookies,
        held: Held::default(),
        pending_all_off: false,
        steady: 0,
        song: Told::new(),
        sample_rate: f64::from(sr),
        latency,
        _half: Arc::clone(&engine),
    };

    Ok(Instantiated {
        plugin: Box::new(clap),
        handle: Some(PluginHandle::Clap(ClapHandle {
            remains: Some(ClapRemains { instance, engine }),
            home: Home::new(bundle),
            gui: None,
        })),
    })
}

// --- plugin state (clap.state) save / load ---------------------------------
//
// Thread model (load-bearing): the CLAP `clap.state` extension is a **main-thread**
// operation on the plugin *instance* — the `!Send` `ClapHandle` the client parks
// on the UI thread — NOT on the `Box<dyn Plugin>` audio processor that lives in
// the engine. So state save/load happens here, off the audio thread, on the
// parked handle, and never touches `mixer.rs`. Built-ins have no chunk (their
// state is their params, already persisted); this is a CLAP-only concern, hence
// it lives behind the `clap` feature on the handle type.

impl ClapHandle {
    /// Mutable access to the parked main-thread `PluginInstance` for the
    /// state-extension calls below. Private: only this module's `save_state` /
    /// `load_state` touch the raw instance, and only on the main thread.
    fn instance_mut(&mut self) -> &mut PluginInstance<ApplauseHost> {
        &mut self.remains.as_mut().expect("not dropped yet").instance
    }

    /// What the plugin calls its notes, by key: how a drum plugin says which
    /// drum is where (`clap.note-name`). Empty for one that has nothing to say.
    /// A name given to every key at once names none of them, and is left out.
    pub fn note_names(&mut self) -> Vec<(u8, String)> {
        let mut h = self.instance_mut().plugin_handle();
        let Some(ext) = h.get_extension::<PluginNoteName>() else {
            return Vec::new();
        };
        let mut buffer = NoteNameBuffer::new();
        let mut out: Vec<(u8, String)> = Vec::new();
        // As many as there can be, whatever it says: a name a key a channel.
        for i in 0..ext.count(&mut h).min(128 * 17) as u32 {
            let Some(said) = ext.get(&mut h, i, &mut buffer) else {
                continue;
            };
            let key = said.key.into_specific().filter(|k| *k < 128);
            let name = String::from_utf8_lossy(said.name).trim().to_string();
            if let Some(key) = key.filter(|_| !name.is_empty()) {
                // The same note on another channel is the same drum here.
                if !out.iter().any(|(k, _)| u16::from(*k) == key) {
                    out.push((key as u8, name));
                }
            }
        }
        out
    }

    /// Enumerate the plugin's parameters via the `clap.params` extension, on the
    /// **main-thread** handle (off the audio thread). Each entry carries the
    /// stable id, display name, plain min/max/default, the *current* value read
    /// back from the live plugin, and a `stepped` flag (CLAP `IS_STEPPED`/
    /// `IS_ENUM`). Returns an empty vec for a plugin that doesn't implement
    /// `clap.params` (or has no parameters) — the caller treats that as "no
    /// editable params; use the plugin's own GUI".
    ///
    /// Hidden parameters (CLAP `IS_HIDDEN`) are skipped: they aren't meant to be
    /// shown to the user. Read-only params are kept (a UI can show them disabled),
    /// but their `stepped` flag still flows through.
    pub fn params(&mut self) -> Vec<ParamInfo> {
        let mut out = self.param_list();
        let all = Instant::now() + Duration::from_secs(3600);
        self.read_params(&mut out, &|_| false, all);
        out
    }

    /// Read what the parameters in `params` are at into their `value`s, all but
    /// those `skip` names, until it is `until`: one at least, and as many as
    /// there is time for. Returns how many it got through.
    ///
    /// Apart from [`param_list`](Self::param_list) because of what it can cost.
    /// Most plugins answer in well under a microsecond; Six Sines takes 160 for
    /// each of its 2,560, which is the better part of half a second.
    pub fn read_params(
        &mut self,
        params: &mut [ParamInfo],
        skip: &dyn Fn(u32) -> bool,
        until: Instant,
    ) -> usize {
        let mut h = self.instance_mut().plugin_handle();
        let Some(ext) = h.get_extension::<PluginParams>() else {
            return params.len();
        };
        for (n, info) in params.iter_mut().enumerate() {
            if let Some(id) = ClapId::from_raw(info.id).filter(|_| !skip(info.id)) {
                // One the plugin will not report stays at its default.
                if let Some(value) = ext.get_value(&mut h, id) {
                    info.value = value as f32;
                }
            }
            if Instant::now() >= until {
                return n + 1;
            }
        }
        params.len()
    }

    /// [`params`](Self::params), each with its default for a value.
    pub fn param_list(&mut self) -> Vec<ParamInfo> {
        let instance = self.instance_mut();
        let mut h = instance.plugin_handle();
        let Some(params) = h.get_extension::<PluginParams>() else {
            return Vec::new();
        };
        let count = params.count(&mut h);
        let mut out = Vec::with_capacity(count as usize);
        let mut buf = ParamInfoBuffer::new();
        for i in 0..count {
            let Some(info) = params.get_info(&mut h, i, &mut buf) else {
                continue;
            };
            if info.flags.contains(ParamInfoFlags::IS_HIDDEN) {
                continue;
            }
            let name = String::from_utf8_lossy(info.name).into_owned();
            out.push(ParamInfo {
                id: info.id.get(),
                name,
                min: info.min_value as f32,
                max: info.max_value as f32,
                value: info.default_value as f32,
                default: info.default_value as f32,
                stepped: info
                    .flags
                    .intersects(ParamInfoFlags::IS_STEPPED | ParamInfoFlags::IS_ENUM),
                // CLAP has no flag for it, and guessing from the name would be
                // wrong for somebody. A hosted plugin's own GUI is where its
                // curve lives; the generic editor draws it linear and says so
                // by being linear.
                logarithmic: false,
                choices: Vec::new(),
                section: None,
                groups: Vec::new(),
                said: &[],
            });
        }
        out
    }

    /// Whether the plugin's GUI is currently **created** (its `clap.gui` resources
    /// are allocated). NOTE: an embedded GUI can be created-but-*hidden* (the user
    /// closed its host window but we kept the GUI for a cheap reopen — see
    /// [`Self::hide_gui`]), so this can be `true` while nothing is on screen. Use
    /// [`Self::gui_visible`] for "is the GUI actually shown".
    pub fn gui_open(&self) -> bool {
        self.gui.is_some()
    }

    /// Whether the plugin's GUI is created **and currently visible** (shown on
    /// screen). `false` for a created-but-hidden embedded GUI, or no GUI at all.
    /// This is what a UI should report as "GUI open" and what an open request
    /// should treat as "already open".
    pub fn gui_visible(&self) -> bool {
        matches!(self.gui, Some(GuiOpen { visible: true, .. }))
    }

    /// Whether the plugin has a created **embedded** GUI that is currently
    /// **hidden** — the hide-and-reuse state a reopen can resurrect with a cheap
    /// [`Self::show_gui`] into the existing host window (rather than a fresh
    /// create+set_parent into a new one). `false` for visible, floating, or absent
    /// GUIs.
    pub fn gui_hidden_embedded(&self) -> bool {
        matches!(
            self.gui,
            Some(GuiOpen {
                floating: false,
                visible: false,
                ..
            })
        )
    }

    /// Whether the plugin even implements `clap.gui` (so a UI can grey out "Open
    /// GUI" for plugins that have none).
    pub fn has_gui(&mut self) -> bool {
        let instance = self.instance_mut();
        let h = instance.plugin_handle();
        h.get_extension::<PluginGui>().is_some()
    }

    /// Decide how to open this plugin's GUI without opening anything yet: query
    /// `clap.gui` (`get_preferred_api` + `is_api_supported`) and run the pure
    /// `negotiate_gui` selection. Returns the chosen [`GuiPlan`] (API +
    /// floating-vs-embedded), or an error if the plugin has no `clap.gui` / no
    /// usable API.
    ///
    /// The windowing layer calls this first: a `floating` plan opens synchronously
    /// via [`Self::open_gui_floating`]; an embedded plan means the host must create
    /// a parent window and then call [`Self::open_gui_embedded`] with its handle.
    /// A no-op error path if the GUI is already open is the caller's concern.
    pub fn plan_gui(&mut self) -> Result<GuiPlan, String> {
        let instance = self.instance_mut();
        let mut h = instance.plugin_handle();
        let gui = h
            .get_extension::<PluginGui>()
            .ok_or("plugin has no clap.gui extension")?;
        // The plugin's stated preference, mapped to a standard `'static` API
        // (custom APIs we can't host fall through to the platform default).
        let preferred = gui.get_preferred_api(&mut h).and_then(|c| {
            c.api_type.to_standard_api().map(|api| GuiConfiguration {
                api_type: api,
                is_floating: c.is_floating,
            })
        });
        negotiate_gui(preferred, |api, floating| {
            gui.is_api_supported(
                &mut h,
                GuiConfiguration {
                    api_type: api,
                    is_floating: floating,
                },
            )
        })
    }

    /// Whether the plugin's GUI is already **created** (so an open path can skip a
    /// redundant `gui.create` without consulting `clap.gui`). A created-but-hidden
    /// embedded GUI counts as created here — its caller resurrects it via
    /// [`Self::show_gui`], never a second create.
    fn gui_already_open(&self) -> bool {
        self.gui.is_some()
    }

    /// Reset the host reactor's stale "closed"/resize flags from any prior session,
    /// so a freshly opened GUI starts clean. Called by both open paths.
    fn reset_reactor_for_open(&mut self) {
        if let Ok(mut r) = self
            .instance_mut()
            .access_shared_handler(|s| s)
            .reactor
            .lock()
        {
            r.closed = false;
            r.requested_resize = None;
        }
    }

    /// Create + show the plugin's **own floating window** via `clap.gui` — the
    /// plugin owns a top-level window the host never embeds. This is the
    /// hardware-confirmed path (Cardinal/VCV Rack).
    ///
    /// Flow (CLAP §gui, floating): `create(is_floating=true)` → `suggest_title` →
    /// `show`. We deliberately skip `set_transient` (it needs the host window's raw
    /// handle; a floating window merely won't always stay above ours — acceptable
    /// for the prototype).
    ///
    /// `plan` must be a `floating` plan from [`Self::plan_gui`]. Idempotent: a
    /// no-op if a GUI is already open. Returns an error string describing which
    /// CLAP step failed (the resources are torn back down on show-failure).
    pub fn open_gui_floating(&mut self, plan: GuiPlan, title: &str) -> Result<(), String> {
        if self.gui_already_open() {
            return Ok(());
        }
        debug_assert!(
            plan.floating,
            "open_gui_floating called with an embedded plan"
        );
        self.reset_reactor_for_open();

        let api = plan.api;
        let instance = self.instance_mut();
        let mut h = instance.plugin_handle();
        let gui = h
            .get_extension::<PluginGui>()
            .ok_or("plugin has no clap.gui extension")?;

        let config = GuiConfiguration {
            api_type: api,
            is_floating: true,
        };
        gui.create(&mut h, config)
            .map_err(|e| format!("gui.create (floating): {e}"))?;

        if let Ok(ctitle) = std::ffi::CString::new(title) {
            gui.suggest_title(&mut h, &ctitle);
        }
        if let Err(e) = gui.show(&mut h) {
            // Creation succeeded but show failed: tear the resources back down so
            // we don't leak a half-open GUI.
            gui.destroy(&mut h);
            return Err(format!("gui.show (floating): {e}"));
        }

        self.gui = Some(GuiOpen {
            floating: true,
            visible: true,
        });
        Ok(())
    }

    /// Create + embed the plugin's GUI into a **host-provided parent window** via
    /// `clap.gui` — for plugins that don't support a floating window (Surge XT,
    /// Six Sines, …). `x11_window` is the parent's X11 window id (from the host
    /// window's `raw-window-handle`); the GUI feature targets X11.
    ///
    /// Flow (CLAP §gui, embedded): `create(is_floating=false)` → `set_scale`
    /// (best-effort) → `set_parent(window)` → `get_size` → `show`. The returned
    /// [`GuiSize`] (the plugin's preferred size, if it reported one) lets the
    /// caller size the host window to match so the embedded UI isn't clipped.
    ///
    /// `plan` must be an embedded plan from [`Self::plan_gui`]. Idempotent: a no-op
    /// (returns `Ok(None)`) if a GUI is already open.
    ///
    /// # Safety
    ///
    /// The caller must ensure `x11_window` is a valid, still-live X11 window for as
    /// long as this GUI is open (until [`Self::close_gui`]): destroy the GUI before
    /// the window.
    pub unsafe fn open_gui_embedded(
        &mut self,
        plan: GuiPlan,
        x11_window: std::os::raw::c_ulong,
        scale: Option<f64>,
    ) -> Result<Option<GuiSize>, String> {
        if self.gui_already_open() {
            return Ok(None);
        }
        debug_assert!(
            !plan.floating,
            "open_gui_embedded called with a floating plan"
        );
        self.reset_reactor_for_open();

        let api = plan.api;
        let instance = self.instance_mut();
        let mut h = instance.plugin_handle();
        let gui = h
            .get_extension::<PluginGui>()
            .ok_or("plugin has no clap.gui extension")?;

        let config = GuiConfiguration {
            api_type: api,
            is_floating: false,
        };
        gui.create(&mut h, config)
            .map_err(|e| format!("gui.create (embedded): {e}"))?;

        // Optional scale (X11 uses physical pixels; honoring the host's scale keeps
        // the UI crisp). Best-effort: some plugins compute their own DPI.
        if let Some(s) = scale {
            let _ = gui.set_scale(&mut h, s);
        }

        // Parent the plugin into the host window. SAFETY: forwarded from this
        // method's contract — the caller guarantees `x11_window` is valid for the
        // GUI's lifetime.
        let window = GuiWindow::from_x11_handle(x11_window);
        if let Err(e) = unsafe { gui.set_parent(&mut h, window) } {
            gui.destroy(&mut h);
            return Err(format!("gui.set_parent: {e}"));
        }

        // The plugin's preferred initial size, so the caller can fit the host
        // window. `None` for a plugin that doesn't report one (the caller keeps a
        // sensible default).
        let size = gui.get_size(&mut h);

        // The answer says nothing: the older JUCE wrapper and CLAP's own helper
        // library say no whatever happens, and other hosts do not ask.
        let _ = gui.show(&mut h);

        self.gui = Some(GuiOpen {
            floating: false,
            visible: true,
        });
        Ok(size)
    }

    /// Whether the currently open GUI is embedded (drawn into a host window) rather
    /// than floating. `false` when no GUI is open. The windowing layer uses this to
    /// decide whether a host window needs despawning on close.
    pub fn gui_is_embedded(&self) -> bool {
        matches!(
            self.gui,
            Some(GuiOpen {
                floating: false,
                ..
            })
        )
    }

    /// Drain any pending parent-resize the *embedded* plugin requested via
    /// `clap.gui` `request_resize` since the last call. The windowing layer resizes
    /// the host window to match. `None` for a floating GUI or when nothing was
    /// requested.
    pub fn take_requested_resize(&mut self) -> Option<(u32, u32)> {
        if !self.gui_is_embedded() {
            return None;
        }
        let r = self.instance_mut().access_shared_handler(|s| s);
        let mut g = r.reactor.lock().ok()?;
        g.requested_resize.take().map(|s| (s.width, s.height))
    }

    /// Whether the plugin has said, since last asked, that its values changed.
    pub fn take_stale(&mut self) -> bool {
        self.instance_mut()
            .access_shared_handler(|s| s.stale.swap(false, std::sync::atomic::Ordering::AcqRel))
    }

    /// Its latency, if it has said since last asked that it is another.
    pub fn take_latency(&mut self) -> Option<u32> {
        let late = self
            .instance_mut()
            .access_shared_handler(|s| s.late.swap(false, std::sync::atomic::Ordering::AcqRel));
        late.then(|| query_latency(self.instance_mut()))
    }

    /// Hide + destroy the plugin's GUI (`clap.gui`), if open. A no-op otherwise.
    /// Also clears the host reactor (registered timers/fds) so the pump goes
    /// quiet. Idempotent and safe to call at teardown.
    pub fn close_gui(&mut self) {
        if self.gui.take().is_none() {
            return;
        }
        {
            let instance = self.instance_mut();
            let mut h = instance.plugin_handle();
            if let Some(gui) = h.get_extension::<PluginGui>() {
                let _ = gui.hide(&mut h); // best-effort; some plugins no-op hide
                gui.destroy(&mut h);
            }
        }
        // The plugin should have unregistered its timers/fds during destroy, but
        // clear defensively so a misbehaving plugin can't keep the pump busy.
        if let Ok(mut r) = self
            .instance_mut()
            .access_shared_handler(|s| s)
            .reactor
            .lock()
        {
            r.timers.clear();
            r.fds.clear();
            r.closed = false;
            r.requested_resize = None;
        }
    }

    /// **Hide** a created *embedded* GUI without destroying it (`clap.gui` `hide`,
    /// which the spec defines as "should not free the resources … just hide it").
    /// This is the hide half of hide-and-reuse: the user closed the host window, so
    /// we stop showing the plugin but keep its GUI created (and its X11 child still
    /// parented into the — now unmapped — host window), so a reopen is a cheap
    /// [`Self::show_gui`] rather than a destroy→recreate. The reactor (timers/fds)
    /// is left intact so the GUI keeps ticking and is ready to redraw on reshow.
    ///
    /// Returns `true` if it actually hid a visible embedded GUI. A no-op (`false`)
    /// for a floating GUI (the plugin owns its window — the caller should
    /// [`Self::close_gui`] it instead), an already-hidden GUI, or no GUI. The
    /// `closed` flag is reset so a `closed(was_destroyed)` the plugin may fire from
    /// inside `hide` can't make the pump think the GUI is gone.
    pub fn hide_gui(&mut self) -> bool {
        match self.gui {
            Some(GuiOpen {
                floating: false,
                visible: true,
                ..
            }) => {}
            _ => return false,
        }
        {
            let instance = self.instance_mut();
            let mut h = instance.plugin_handle();
            if let Some(gui) = h.get_extension::<PluginGui>() {
                let _ = gui.hide(&mut h); // best-effort; some plugins no-op hide
            }
        }
        if let Some(g) = self.gui.as_mut() {
            g.visible = false;
        }
        if let Ok(mut r) = self
            .instance_mut()
            .access_shared_handler(|s| s)
            .reactor
            .lock()
        {
            r.closed = false;
            r.requested_resize = None;
        }
        true
    }

    /// **Re-show** a created-but-hidden *embedded* GUI (`clap.gui` `show`) — the
    /// show half of hide-and-reuse. The GUI was kept created by [`Self::hide_gui`]
    /// and its child is still parented into the existing host window, so this just
    /// maps it back. Returns `true` if it re-showed a hidden embedded GUI; a no-op
    /// (`false`) for an already-visible GUI, a floating GUI, or no GUI. On a `show`
    /// failure the GUI is destroyed (so we don't leave a wedged half-open GUI) and
    /// `false` is returned — the caller then falls back to a fresh open.
    pub fn show_gui(&mut self) -> bool {
        if !self.gui_hidden_embedded() {
            return false;
        }
        self.reset_reactor_for_open();
        let shown = {
            let instance = self.instance_mut();
            let mut h = instance.plugin_handle();
            let gui = h.get_extension::<PluginGui>();
            // As when it was opened, the answer says nothing.
            gui.map(|gui| gui.show(&mut h)).is_some()
        };
        if shown {
            if let Some(g) = self.gui.as_mut() {
                g.visible = true;
            }
            true
        } else {
            // show failed on the existing GUI — tear it down so the caller can retry
            // from scratch (a fresh create+set_parent into a new host window).
            self.close_gui();
            false
        }
    }

    /// Drive the open plugin GUI's event loop for one host tick: fire any due
    /// `clap.timer` callbacks and any ready `clap.posix-fd` callbacks. Returns
    /// `true` if the plugin reported its floating window was **closed by the user**
    /// (via the `clap.gui` host `closed` callback), so the caller can tear the GUI
    /// down. A no-op (returns `false`) when no GUI is open.
    ///
    /// Must be called on the main thread (the parked handle is `!Send`), once a
    /// frame. To see an editor living on it: `cargo run -p applause-studio
    /// --example editor -- "surge xt clap" --shot out`.
    pub fn pump_gui(&mut self) -> bool {
        // Before the editor check: a plugin can ask for the main thread with
        // no window open.
        let asked = self
            .instance_mut()
            .access_shared_handler(|s| s.callback.swap(false, std::sync::atomic::Ordering::AcqRel));
        if asked {
            self.instance_mut().call_on_main_thread_callback();
        }
        if self.gui.is_none() {
            return false;
        }

        // Snapshot the reactor so we don't hold the lock across plugin callbacks
        // (the plugin may re-enter register/unregister during on_timer/on_fd).
        let now = Instant::now();
        let (due_timers, fds, closed) = {
            let r = self.instance_mut().access_shared_handler(|s| s);
            let Ok(mut g) = r.reactor.lock() else {
                return false;
            };
            let mut due = Vec::new();
            for t in g.timers.iter_mut() {
                if now.duration_since(t.last) >= t.period {
                    t.last = now;
                    due.push(t.id);
                }
            }
            (due, g.fds.clone(), g.closed)
        };

        if closed {
            return true;
        }

        // Fire due timers.
        if !due_timers.is_empty() {
            let instance = self.instance_mut();
            let mut h = instance.plugin_handle();
            if let Some(timer) = h.get_extension::<PluginTimer>() {
                for id in due_timers {
                    timer.on_timer(&mut h, id);
                }
            }
        }

        // Poll + fire ready fds. `poll(2)` with a zero timeout — non-blocking, so
        // the frame is never stalled; the plugin gets a callback only for fds that
        // are actually ready this tick.
        if !fds.is_empty() {
            self.pump_fds(&fds);
        }

        false
    }

    /// `poll(2)` the registered fds (zero timeout) and deliver `on_fd` for each
    /// ready one. Linux/Unix only; the GUI feature targets Linux.
    #[cfg(unix)]
    fn pump_fds(&mut self, fds: &[(RawFd, FdFlags)]) {
        let mut pollfds: Vec<libc::pollfd> = fds
            .iter()
            .map(|(fd, flags)| {
                let mut events: libc::c_short = 0;
                if flags.contains(FdFlags::READ) {
                    events |= libc::POLLIN;
                }
                if flags.contains(FdFlags::WRITE) {
                    events |= libc::POLLOUT;
                }
                libc::pollfd {
                    fd: *fd,
                    events,
                    revents: 0,
                }
            })
            .collect();

        // SAFETY: `pollfds` is a valid, initialized slice of `nfds` pollfd structs;
        // a zero timeout makes this non-blocking and side-effect-free besides
        // filling `revents`.
        let n = unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as libc::nfds_t, 0) };
        if n <= 0 {
            return; // 0 = nothing ready, <0 = EINTR/error — try again next tick
        }

        let instance = self.instance_mut();
        let mut h = instance.plugin_handle();
        let Some(posix) = h.get_extension::<PluginPosixFd>() else {
            return;
        };
        for pfd in &pollfds {
            if pfd.revents == 0 {
                continue;
            }
            let mut flags = FdFlags::empty();
            if pfd.revents & (libc::POLLIN | libc::POLLHUP) != 0 {
                flags |= FdFlags::READ;
            }
            if pfd.revents & libc::POLLOUT != 0 {
                flags |= FdFlags::WRITE;
            }
            if pfd.revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
                flags |= FdFlags::ERROR;
            }
            if !flags.is_empty() {
                posix.on_fd(&mut h, pfd.fd, flags);
            }
        }
    }

    #[cfg(not(unix))]
    fn pump_fds(&mut self, _fds: &[(RawFd, FdFlags)]) {}
}

/// Capture a CLAP plugin's full internal state as an opaque chunk, via the
/// `clap.state` extension on the **main-thread** `handle` (off the audio thread).
///
/// Returns `None` if the plugin does not implement `clap.state` or the save call
/// fails — the caller treats that as "no chunk to persist" (params alone are
/// still saved). The bytes are the plugin's own private format; we never inspect
/// them, only round-trip them through [`load_state`] on the next session.
pub fn save_state(handle: &mut ClapHandle) -> Option<Vec<u8>> {
    let instance = handle.instance_mut();
    let mut h = instance.plugin_handle();
    let state_ext = h.get_extension::<PluginState>()?;
    let mut buf = Vec::new();
    match state_ext.save(&mut h, &mut buf) {
        Ok(()) => Some(buf),
        Err(e) => {
            eprintln!("clap state save failed: {e}");
            None
        }
    }
}

/// Restore a previously [`save_state`]d chunk into a freshly instantiated plugin,
/// via the `clap.state` extension on the **main-thread** `handle`. Returns `true`
/// on success, `false` if the plugin lacks `clap.state` or rejects the data
/// (e.g. a chunk from a different plugin/version) — a failed restore leaves the
/// plugin at its default patch rather than aborting the load.
///
/// Call this right after instantiation and **before** the handle is parked /
/// the processor starts running, so the plugin comes up already holding the
/// saved patch.
pub fn load_state(handle: &mut ClapHandle, data: &[u8]) -> bool {
    let instance = handle.instance_mut();
    let mut h = instance.plugin_handle();
    let Some(state_ext) = h.get_extension::<PluginState>() else {
        return false;
    };
    let mut reader = std::io::Cursor::new(data);
    match state_ext.load(&mut h, &mut reader) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("clap state load failed: {e}");
            false
        }
    }
}

// --- the hosted processor (engine side) ------------------------------------

enum Proc {
    Stopped(StoppedPluginAudioProcessor<ApplauseHost>),
    Started(StartedPluginAudioProcessor<ApplauseHost>),
    Poisoned,
}

/// Which input an effect keys off: its second.
const SIDECHAIN: usize = 1;

struct ClapPlugin {
    proc: Proc,
    kind: PluginKind,
    name: String,
    use_midi: bool,
    inputs: Ports,
    outputs: Ports,
    /// Those past the first, for a track that wants one.
    outs: Vec<Out>,
    /// The side-chain port holds a detector fed for the coming block. If not,
    /// it is silent: a key from an earlier block must not linger.
    keyed: bool,
    in_events: EventBuffer,
    out_events: EventBuffer,
    /// The parameter moves the plugin has not been told of, filled by
    /// [`Plugin::set_param`] on the audio thread and drained into `in_events` at the next
    /// [`Plugin::process`]. CLAP parameter changes are event-driven, so this is
    /// how a host applies a value to a *running* plugin.
    param_changes: Moves,
    /// Parameter moves the *plugin* made, read out of `out_events` after each
    /// block and handed up by [`Plugin::take_param_edits`].
    param_edits: Moves,
    /// See [`query_cookies`]. In order of id.
    cookies: Vec<(ClapId, Cookie)>,
    held: Held,
    pending_all_off: bool,
    steady: u64,
    /// Where the song is, for the next block.
    song: Told,
    sample_rate: f64,
    /// Reported processing latency in samples (queried via `clap.latency` at
    /// instantiate; static for the prototype — runtime latency-change callbacks
    /// are out of scope). The mixer compensates for it (PDC).
    latency: u32,
    /// Last, so that the rest is gone when it is.
    _half: Half,
}

/// Parameter moves on their way in or out, the last of each parameter and one
/// for every parameter there is: a preset is all of them at once.
///
/// Filled on the audio thread, and never grown. Only for a parameter the plugin
/// did not have when it was made can there be no room.
struct Moves {
    /// In the order they were first moved.
    all: Vec<(u32, f32)>,
    /// Every parameter's id, in order, and where in `all` it is.
    at: Vec<(u32, Option<u32>)>,
}

impl Moves {
    fn for_params(cookies: &[(ClapId, Cookie)]) -> Self {
        Self {
            all: Vec::with_capacity(cookies.len() + PARAM_EVENT_CAPACITY),
            at: cookies.iter().map(|(id, _)| (id.get(), None)).collect(),
        }
    }

    fn put(&mut self, id: u32, value: f32) {
        let new = self.all.len();
        let place = match self.at.binary_search_by_key(&id, |(id, _)| *id) {
            Ok(k) => &mut self.at[k].1,
            // One it did not have when it was made.
            Err(_) => &mut self
                .all
                .iter()
                .position(|(of, _)| *of == id)
                .map(|k| k as u32),
        };
        match *place {
            Some(k) => self.all[k as usize].1 = value,
            None if new < self.all.capacity() => {
                *place = Some(new as u32);
                self.all.push((id, value));
            }
            None => {}
        }
    }

    fn take(&mut self, each: &mut dyn FnMut(u32, f32)) {
        for (id, value) in self.all.drain(..) {
            if let Ok(k) = self.at.binary_search_by_key(&id, |(id, _)| *id) {
                self.at[k].1 = None;
            }
            each(id, value);
        }
    }
}

/// The parameter *values* in an output event queue, added to `out`.
///
/// A free function so it can be tested against a queue a test built: a plugin
/// that reports a move is a plugin with a hand on its editor, and there is no
/// other way to make one in a test.
///
/// **Only `param_value`.** CLAP separates a *value* — the parameter now is
/// this, because the user turned it or a preset set it — from a *mod*, which is
/// a temporary offset the plugin is applying and the host must not write down.
/// Recording modulation in the document would have a tremolo fill the undo
/// history.
///
/// The *last* value of a drag is the one that is kept.
fn param_values(events: &EventBuffer, out: &mut Moves) {
    for event in events.iter() {
        let Some(ev) = event.as_event::<ParamValueEvent>() else {
            continue;
        };
        let Some(id) = ev.param_id().map(ClapId::get) else {
            continue;
        };
        out.put(id, ev.value() as f32);
    }
}

/// How many parameters a plugin can have moved in one block that it did not have
/// when it was made.
const PARAM_EVENT_CAPACITY: usize = 256;

/// A velocity as MIDI has it. The softest is 1: with 0 a note-on ends the note.
fn midi_velocity(velocity: f32) -> u8 {
    (velocity.clamp(0.0, 1.0) * 127.0).round().max(1.0) as u8
}

// `StartedPluginAudioProcessor` is `Send`; everything else here is `Send` too.
unsafe impl Send for ClapPlugin {}

impl ClapPlugin {
    /// Read this block's output events for parameter moves the plugin made.
    ///
    /// **Only `param_value`.** CLAP separates a *value* — the parameter now is
    /// this, because the user turned it or a preset set it — from a *mod*,
    /// which is a temporary offset the plugin applies and the host must not
    /// write down. Recording modulation in the document would have a tremolo
    /// fill the undo history.
    fn collect_param_edits(&mut self) {
        param_values(&self.out_events, &mut self.param_edits);
    }

    fn ensure_started(&mut self) {
        if matches!(self.proc, Proc::Stopped(_)) {
            if let Proc::Stopped(s) = std::mem::replace(&mut self.proc, Proc::Poisoned) {
                self.proc = match s.start_processing() {
                    Ok(st) => Proc::Started(st),
                    Err(_) => Proc::Poisoned,
                };
            }
        }
    }

    /// Push the song's changes up to `until`, from number `next`. Returns the
    /// number of the next after that.
    fn push_song(&mut self, mut next: usize, until: u32) -> usize {
        while let Some(at) = self.song.all().get(next).filter(|at| at.frame <= until) {
            self.in_events.push(&clap_transport(at, self.sample_rate));
            next += 1;
        }
        next
    }

    fn push_note(&mut self, ev: &NoteEvent) {
        if let Some((channel, turned)) = self.held.hear(ev) {
            for ev in turned.each(ev.frame(), channel) {
                self.push_on(&ev, channel);
            }
        }
        for channel in self.held.channels(ev) {
            self.push_on(ev, channel);
        }
    }

    /// One event, on one channel.
    fn push_on(&mut self, ev: &NoteEvent, channel: u8) {
        match *ev {
            NoteEvent::On {
                frame,
                pitch,
                velocity,
                ..
            } => {
                if self.use_midi {
                    self.in_events.push(&MidiEvent::new(
                        frame,
                        0,
                        [0x90 | channel, pitch, midi_velocity(velocity)],
                    ));
                } else {
                    let pckn = Pckn::new(0u16, u16::from(channel), pitch as u16, 0u32);
                    self.in_events
                        .push(&NoteOnEvent::new(frame, pckn, velocity as f64));
                }
            }
            NoteEvent::Off { frame, pitch, .. } => {
                let speed = self.held.lifted(channel, pitch).unwrap_or(0.0);
                if self.use_midi {
                    self.in_events
                        .push(&MidiEvent::new(frame, 0, [0x80 | channel, pitch, seven(speed)]));
                } else {
                    let pckn = Pckn::new(0u16, u16::from(channel), pitch as u16, 0u32);
                    self.in_events.push(&NoteOffEvent::new(frame, pckn, speed.into()));
                }
            }
            // Channel-voice controllers have no typed clack equivalent, so they
            // always go as raw 3-byte MIDI (most CLAP instruments
            // with a note port accept the MIDI dialect).
            NoteEvent::Cc {
                frame,
                controller,
                value,
                ..
            } => {
                self.in_events
                    .push(&MidiEvent::new(frame, 0, [0xB0 | channel, controller, value]));
            }
            NoteEvent::PitchBend { frame, value, .. } => {
                let u = (value as i32 + 8192).clamp(0, 16383) as u16;
                self.in_events.push(&MidiEvent::new(
                    frame,
                    0,
                    [0xE0 | channel, (u & 0x7F) as u8, (u >> 7) as u8],
                ));
            }
            NoteEvent::ProgramChange { frame, program, .. } => {
                self.in_events
                    .push(&MidiEvent::new(frame, 0, [0xC0 | channel, program, 0]));
            }
            NoteEvent::ChannelPressure { frame, value, .. } => {
                self.in_events
                    .push(&MidiEvent::new(frame, 0, [0xD0 | channel, value, 0]));
            }
            // A note expression names its note by key — any note id, since
            // the note-ons above give none, and any channel, since it says none. A plugin that only takes MIDI has
            // no way to hear one note's bend, and is not sent it.
            NoteEvent::Expression {
                frame,
                pitch,
                which,
                value,
            } => {
                if self.use_midi {
                    // Except how hard its key is pressed.
                    if which == NoteExpr::Pressure {
                        self.in_events
                            .push(&MidiEvent::new(frame, 0, [0xA0 | channel, pitch, seven(value)]));
                    }
                    return;
                }
                let kind = match which {
                    NoteExpr::Pressure => NoteExpressionType::Pressure,
                    NoteExpr::Tuning => NoteExpressionType::Tuning,
                    NoteExpr::Modulation => NoteExpressionType::Brightness,
                };
                let on = match which {
                    NoteExpr::Pressure => Match::Specific(u16::from(channel)),
                    _ => Match::All,
                };
                let pckn = Pckn::new(0u16, on, pitch as u16, Match::All);
                self.in_events
                    .push(&NoteExpressionEvent::new(frame, pckn, kind, value as f64));
            }
            // Writing for the built-in instruments: CLAP has no place for it.
            NoteEvent::Mark { .. } | NoteEvent::Length { .. } | NoteEvent::Slur { .. } => {}
            // Said with its off.
            NoteEvent::Lift { .. } => {}
        }
    }
}

impl Drop for ClapPlugin {
    /// Deactivating is the main thread's, and processing has to have stopped.
    fn drop(&mut self) {
        if let Proc::Started(running) = std::mem::replace(&mut self.proc, Proc::Poisoned) {
            running.stop_processing();
        }
    }
}

impl Plugin for ClapPlugin {
    fn kind(&self) -> PluginKind {
        self.kind
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn latency(&self) -> u32 {
        self.latency
    }
    fn prepare(&mut self, _sr: f32, _block: usize) {
        // Already activated at instantiate time for the engine's sample rate.
    }

    /// The engine's detector into the plugin's second input, for the next
    /// [`process`](Self::process) only. An effect without one keys off its own
    /// input, like a built-in with no side-chain.
    fn set_sidechain(&mut self, detector: &[f32]) {
        for c in self.inputs.port(SIDECHAIN) {
            let n = detector.len().min(c.len());
            c[..n].copy_from_slice(&detector[..n]);
            c[n..].fill(0.0);
            self.keyed = true;
        }
    }

    fn follows_song(&self) -> bool {
        true
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        self.song.set(song);
    }

    fn outs(&self) -> Vec<Out> {
        self.outs.clone()
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        self.process_outs(l, r, notes, &mut Outs::none());
    }

    fn process_outs(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        notes: &[NoteEvent],
        outs: &mut Outs<'_>,
    ) {
        let n = (l.len().min(r.len()))
            .min(self.inputs.room())
            .min(self.outputs.room());
        self.ensure_started();

        // build the input event list
        self.in_events.clear();
        if self.pending_all_off {
            self.pending_all_off = false;
            for ev in self.held.release() {
                self.push_note(&ev);
            }
        }
        // Fold in any parameter changes queued since the last block (set_param
        // pushed them into the pre-allocated `param_changes` from the audio
        // thread). Deliver them at frame 0 of this block, then clear the queue.
        // Before the notes: the queue has to be in order of time.
        let (cookies, events) = (&self.cookies, &mut self.in_events);
        self.param_changes.take(&mut |id, value| {
            let Some(clap_id) = ClapId::from_raw(id) else {
                return;
            };
            let known = cookies.binary_search_by_key(&id, |(id, _)| id.get());
            let cookie = known.map_or(Cookie::empty(), |at| cookies[at].1);
            let all = Pckn::new(0u16, 0u16, Match::All, Match::All);
            events.push(&ParamValueEvent::new(0, clap_id, all, value as f64, cookie));
        });
        // The song at the start of the block is an argument to `process`; where
        // it changes inside the block is an event among the notes.
        let transport = self.song.all().first();
        let transport = transport.map(|at| clap_transport(at, self.sample_rate));
        let mut change = 1;
        for ev in notes {
            change = self.push_song(change, ev.frame());
            self.push_note(ev);
        }
        self.push_song(change, u32::MAX);
        self.song.clear();

        // An instrument's inputs, and what an effect has past its side-chain,
        // are wired to nothing and stay as silent as they were made.
        if self.kind == PluginKind::Effect {
            self.inputs.put(&l[..n], &r[..n]);
            if !self.keyed {
                for c in self.inputs.port(SIDECHAIN) {
                    c[..n].fill(0.0);
                }
            }
        }
        self.outputs.hush(n);

        let started = match &mut self.proc {
            Proc::Started(s) => s,
            _ => {
                // poisoned: silence an instrument, pass an effect through
                if self.kind == PluginKind::Instrument {
                    l[..n].iter_mut().for_each(|s| *s = 0.0);
                    r[..n].iter_mut().for_each(|s| *s = 0.0);
                }
                return;
            }
        };

        let in_events = InputEvents::from_buffer(&self.in_events);
        self.out_events.clear();
        let mut out_events = OutputEvents::from_buffer(&mut self.out_events);
        let steady = self.steady;
        let _ = started.process(
            &self.inputs.inputs(n),
            &mut self.outputs.outputs(n),
            &in_events,
            &mut out_events,
            Some(steady),
            transport.as_ref(),
        );

        // What the plugin said while it ran. `out_events` was already being
        // cleared and handed to `process` every block and its contents thrown
        // away — which is the whole of the "a CLAP knob never reaches the
        // document" gap, because this queue is the *only* place a CLAP plugin
        // reports its own parameter moves while it is active.
        self.collect_param_edits();

        self.steady += n as u64;
        self.outputs.take(0, &mut l[..n], &mut r[..n]);
        for (place, &id) in outs.ids().iter().enumerate() {
            let [l, r] = outs.at(place);
            self.outputs.take(id.into(), &mut l[..n], &mut r[..n]);
        }
        self.keyed = false;
    }

    fn params(&self) -> Vec<ParamInfo> {
        // Enumeration is a main-thread operation on the `clap.params` extension of
        // the parked `!Send` instance, not on this `Send` audio processor — see
        // [`PluginHandle::param_list`], which is who to ask.
        Vec::new()
    }

    /// Apply a parameter value to the **running** CLAP plugin. Called on the
    /// audio thread. CLAP parameters are event-driven, so it is written down for
    /// the next [`process`](Self::process), which delivers the last of each.
    fn set_param(&mut self, id: u32, value: f32) {
        self.param_changes.put(id, value);
    }

    fn all_notes_off(&mut self) {
        self.pending_all_off = true;
    }

    fn take_param_edits(&mut self, report: &mut dyn FnMut(u32, f32)) {
        self.param_edits.take(report);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_plugin::BuiltinId;
    use applause_plugin::MAX_BLOCK;
    use clack_host::events::event_types::TransportEvent;

    #[test]
    fn clap_plugins_are_looked_for_where_the_standard_says() {
        // `CLAP_PATH` first, then the user's folder, then the system's — not
        // just the one folder the first machine kept its plugins in.
        let env = |name: &str| match name {
            "HOME" => Some("/home/a".to_string()),
            "CLAP_PATH" => Some("/opt/clap:$HOME/more".to_string()),
            _ => None,
        };
        let roots: Vec<String> = clap_roots(&env)
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        assert_eq!(
            roots,
            [
                "/opt/clap",
                "/home/a/more",
                "/home/a/.clap",
                "/usr/lib/clap",
                "/usr/lib64/clap",
                "/usr/local/lib/clap"
            ]
        );
        // No `HOME`, no `CLAP_PATH`: the system folders, and nothing made up.
        let bare = clap_roots(&|_| None);
        assert_eq!(bare.len(), 3);
        assert!(bare.iter().all(|p| p.starts_with("/usr")));
    }

    /// The collector, against a queue built by hand — because the only way to
    /// make a real plugin report a move is to put a hand on its editor.
    #[test]
    fn only_a_parameter_value_is_a_move_and_a_modulation_is_not() {
        use clack_host::events::event_types::ParamModEvent;

        let mut queue = EventBuffer::with_capacity(8);
        let pckn = Pckn::new(0u16, 0u16, Match::All, Match::All);
        queue.push(&ParamValueEvent::new(
            0,
            ClapId::new(3),
            pckn,
            0.25,
            Cookie::empty(),
        ));
        // A tremolo's worth of modulation, which the document must never see:
        // it is an offset the plugin is applying, not a value the user set, and
        // writing it down would fill the undo history at audio rate.
        queue.push(&ParamModEvent::new(
            0,
            ClapId::new(3),
            pckn,
            -0.5,
            Cookie::empty(),
        ));
        queue.push(&ParamValueEvent::new(
            0,
            ClapId::new(4),
            pckn,
            0.75,
            Cookie::empty(),
        ));

        let mut out = Moves::for_params(&[]);
        param_values(&queue, &mut out);
        assert_eq!(out.all, vec![(3, 0.25), (4, 0.75)]);
    }

    #[test]
    fn the_softest_note_is_still_a_note() {
        let all = [0.0, 0.001, 0.5, 1.0].map(midi_velocity);
        assert_eq!(all, [1, 1, 64, 127]);
    }

    /// A preset moves everything at once, and the values a project has for a big
    /// plugin all arrive before its first block. Nothing is allocated for either.
    #[test]
    fn a_move_of_every_parameter_there_is_arrives_and_a_flood_keeps_the_last() {
        let known: Vec<_> = (0..3000)
            .map(|id| (ClapId::new(id * 2), Cookie::empty()))
            .collect();
        let mut moves = Moves::for_params(&known);
        let room = moves.all.capacity();
        for round in 0..3 {
            for (id, _) in &known {
                moves.put(id.get(), (id.get() + round) as f32);
            }
        }
        // Some it did not have when it was made: as many as there is room for.
        for id in 0..500 {
            moves.put(id * 2 + 1, 0.0);
            moves.put(id * 2 + 1, 1.0);
        }
        assert_eq!(moves.all.capacity(), room, "the buffer was grown");
        let mut heard = Vec::new();
        moves.take(&mut |id, v| heard.push((id, v)));
        assert_eq!(heard.len(), 3000 + PARAM_EVENT_CAPACITY);
        assert!(heard[..3000].iter().all(|(id, v)| *v == (id + 2) as f32));
        assert!(heard[3000..].iter().all(|(id, v)| id % 2 == 1 && *v == 1.0));
        moves.put(4, 0.5);
        moves.take(&mut |id, v| heard.push((id, v)));
        assert_eq!(heard.last(), Some(&(4, 0.5)), "and there is room again");
    }

    #[test]
    fn a_flood_is_bounded_rather_than_grown() {
        let mut queue = EventBuffer::with_capacity(PARAM_EVENT_CAPACITY * 2);
        let pckn = Pckn::new(0u16, 0u16, Match::All, Match::All);
        for i in 0..PARAM_EVENT_CAPACITY as u32 * 2 {
            queue.push(&ParamValueEvent::new(
                0,
                ClapId::new(i % 64),
                pckn,
                i as f64,
                Cookie::empty(),
            ));
        }
        let mut out = Moves::for_params(&[]);
        let room = out.all.capacity();
        param_values(&queue, &mut out);
        assert_eq!((out.all.len(), out.all[0]), (64, (0, 448.0)));
        assert_eq!(out.all.capacity(), room, "the buffer was grown");
    }

    /// **A quiet plugin reports nothing, and a value the host set is not a
    /// move.**
    ///
    /// The risk in reporting a plugin's own parameter moves, checked against
    /// real plugins rather than a stub. `collect_param_edits` reads the
    /// plugin's *output* event queue, and
    /// if a plugin echoed back what it was given — or narrated its internal
    /// modulation as parameter values — the document would fill with edits
    /// nobody made: an undo entry per block, a project that is dirty the moment
    /// it opens, and an automated parameter dragged off its lane.
    ///
    /// CLAP says a plugin must not do either (a *value* is a change, a *mod* is
    /// an offset and is a different event), and this is the check that the
    /// plugins on this machine agree.
    #[test]
    fn a_clap_plugin_reports_no_parameter_moves_of_its_own_accord() {
        let _alone = crate::real_plugins::alone();
        let all = scan();
        let clap: Vec<_> = all
            .iter()
            .filter(|d| matches!(d.key, PluginKey::Clap { .. }))
            .collect();
        if clap.is_empty() {
            eprintln!("no CLAP plugins installed — skipping");
            return;
        }

        let mut checked = 0;
        for desc in clap.iter().take(8) {
            let Ok(mut got) = instantiate(desc, 48_000.0, MAX_BLOCK) else {
                continue;
            };
            let params = match got.handle.as_mut() {
                Some(PluginHandle::Clap(h)) => h.params(),
                _ => Vec::new(),
            };
            let mut l = vec![0.0f32; MAX_BLOCK];
            let mut r = vec![0.0f32; MAX_BLOCK];

            // Playing, with a note held for the instruments, so anything that
            // narrates its own envelopes has the chance to.
            let mut reported = Vec::new();
            for b in 0..20 {
                let notes: &[NoteEvent] = match b {
                    0 => &[NoteEvent::On {
                        frame: 0,
                        pitch: 60,
                        velocity: 0.8,
                        channel: 0,
                    }],
                    _ => &[],
                };
                got.plugin.process(&mut l, &mut r, notes);
                got.plugin
                    .take_param_edits(&mut |id, v| reported.push((id, v)));
            }
            assert!(
                reported.is_empty(),
                "'{}' reported {reported:?} with nobody touching it",
                desc.name
            );

            // And now the host sets one. An echo would be indistinguishable
            // from a user's move at every layer above this.
            if let Some(p) = params.first() {
                let value = (p.min + p.max) * 0.5;
                got.plugin.set_param(p.id, value);
                for _ in 0..8 {
                    got.plugin.process(&mut l, &mut r, &[]);
                    got.plugin
                        .take_param_edits(&mut |id, v| reported.push((id, v)));
                }
                assert!(
                    reported.is_empty(),
                    "'{}' echoed the value the host set it: {reported:?}",
                    desc.name
                );
                checked += 1;
            }
            drop(got.handle);
        }
        eprintln!("{checked} CLAP plugin(s) checked for spurious parameter reports");
    }

    /// Hosts a real CLAP instrument + effect if the machine has them. Skips
    /// (passes) when `~/.clap` has no usable plugins, so CI without plugins is
    /// fine; here it proves Six Sines is audible and an effect alters audio.
    #[test]
    fn hosts_a_real_clap_instrument_and_effect_if_present() {
        let _alone = crate::real_plugins::alone();
        let all = scan();
        let clap: Vec<_> = all
            .iter()
            .filter(|d| matches!(d.key, PluginKey::Clap { .. }))
            .collect();
        if clap.is_empty() {
            eprintln!("no CLAP plugins installed — skipping");
            return;
        }

        // instrument: prefer Six Sines, else any instrument
        let inst = clap
            .iter()
            .find(|d| d.name == "Six Sines")
            .or_else(|| clap.iter().find(|d| d.kind == PluginKind::Instrument))
            .copied();
        if let Some(desc) = inst {
            let mut got = instantiate(desc, 48_000.0, MAX_BLOCK).expect("instantiate instrument");
            let mut l = vec![0.0f32; MAX_BLOCK];
            let mut r = vec![0.0f32; MAX_BLOCK];
            let mut peak = 0.0f32;
            for b in 0..40 {
                let notes: &[NoteEvent] = if b == 0 {
                    &[NoteEvent::On {
                        frame: 0,
                        pitch: 60,
                        velocity: 0.8,
                        channel: 0,
                    }]
                } else {
                    &[]
                };
                l.iter_mut().for_each(|s| *s = 0.0);
                r.iter_mut().for_each(|s| *s = 0.0);
                got.plugin.process(&mut l, &mut r, notes);
                for s in l.iter().chain(r.iter()) {
                    peak = peak.max(s.abs());
                }
            }
            assert!(
                peak > 1e-4,
                "CLAP instrument '{}' should be audible, peak={peak}",
                desc.name
            );
            drop(got.handle); // unload
        }

        // effect: prefer Airwindows, else any effect
        let fx = clap
            .iter()
            .find(|d| d.name == "Airwindows Consolidated")
            .or_else(|| clap.iter().find(|d| d.kind == PluginKind::Effect))
            .copied();
        if let Some(desc) = fx {
            if let Ok(mut got) = instantiate(desc, 48_000.0, MAX_BLOCK) {
                let mut rng: u32 = 0x1234_5678;
                let mut noise = || {
                    rng ^= rng << 13;
                    rng ^= rng >> 17;
                    rng ^= rng << 5;
                    (rng as f32 / u32::MAX as f32) * 2.0 - 1.0
                };
                let mut out_energy = 0.0f64;
                for _ in 0..40 {
                    let mut l: Vec<f32> = (0..MAX_BLOCK).map(|_| noise() * 0.4).collect();
                    let mut r = l.clone();
                    got.plugin.process(&mut l, &mut r, &[]);
                    out_energy += l.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>();
                }
                assert!(
                    out_energy > 1e-6,
                    "CLAP effect '{}' produced silence",
                    desc.name
                );
                drop(got.handle);
            }
        }
    }

    /// A note expression reaches a real CLAP synth as one: a held note bent
    /// +12 semitones by `Expression` plays an octave up. Six Sines, whose
    /// default patch is a sine, so counting crossings is enough.
    #[test]
    fn a_note_expression_bends_a_real_clap_synth_if_present() {
        let _alone = crate::real_plugins::alone();
        let all = scan();
        let Some(desc) = all
            .iter()
            .find(|d| matches!(d.key, PluginKey::Clap { .. }) && d.name == "Six Sines")
        else {
            eprintln!("Six Sines not installed — skipping");
            return;
        };
        let render = |bend: Option<f32>| {
            let mut got = instantiate(desc, 48_000.0, MAX_BLOCK).expect("instantiate");
            let mut out = Vec::new();
            for b in 0..60 {
                let mut notes = Vec::new();
                if b == 0 {
                    notes.push(NoteEvent::On {
                        frame: 0,
                        pitch: 57,
                        velocity: 0.8,
                        channel: 0,
                    });
                    if let Some(value) = bend {
                        notes.push(NoteEvent::Expression {
                            frame: 0,
                            pitch: 57,
                            which: NoteExpr::Tuning,
                            value,
                        });
                    }
                }
                let (mut l, mut r) = (vec![0.0f32; MAX_BLOCK], vec![0.0f32; MAX_BLOCK]);
                got.plugin.process(&mut l, &mut r, &notes);
                if b >= 20 {
                    out.extend(l);
                }
            }
            drop(got.handle);
            out.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
        };
        let (plain, bent) = (render(None), render(Some(12.0)));
        assert!(plain > 10, "it should sound: {plain} crossings");
        let ratio = bent as f32 / plain as f32;
        assert!(
            (ratio - 2.0).abs() < 0.15,
            "an octave up: {bent} vs {plain}"
        );
    }

    /// The server-side resolver: a built-in `PluginRef` always resolves and is
    /// audible; a real CLAP instrument resolved *through a `PluginRef`* (the
    /// model-level key the command layer carries) is also audible if present —
    /// mirroring the test above but exercising `instantiate_plugin_ref`.
    #[test]
    fn instantiate_plugin_ref_resolves_builtin_and_clap() {
        let _alone = crate::real_plugins::alone();
        use applause_plugin::PluginRef;

        // built-in instrument via a PluginRef: always available, must be audible.
        let r = PluginRef::Builtin(BuiltinId::PolySynth);
        let mut got = instantiate_plugin_ref(&r, 48_000.0, MAX_BLOCK).expect("builtin via ref");
        assert!(got.handle.is_none(), "built-ins carry no clap handle");
        let mut peak = 0.0f32;
        for b in 0..8 {
            let mut l = vec![0.0f32; MAX_BLOCK];
            let mut rr = vec![0.0f32; MAX_BLOCK];
            let notes: &[NoteEvent] = if b == 0 {
                &[NoteEvent::On {
                    frame: 0,
                    pitch: 69,
                    velocity: 1.0,
                    channel: 0,
                }]
            } else {
                &[]
            };
            got.plugin.process(&mut l, &mut rr, notes);
            for s in l.iter().chain(rr.iter()) {
                peak = peak.max(s.abs());
            }
        }
        assert!(
            peak > 0.05,
            "built-in instrument via ref should be audible, peak={peak}"
        );

        // a real CLAP instrument via a PluginRef::Clap, if the machine has one.
        // Prefer Six Sines (audible on a bare note), like the test above — some
        // instruments (e.g. Cardinal) are silent until a patch is loaded.
        let clap_insts: Vec<PluginDesc> = scan()
            .into_iter()
            .filter(|d| d.kind == PluginKind::Instrument && matches!(d.key, PluginKey::Clap { .. }))
            .collect();
        let inst = clap_insts.iter().find(|d| d.name == "Six Sines").cloned();
        let Some(desc) = inst else {
            eprintln!("no known-audible CLAP instrument (Six Sines) installed — skipping the clap-ref half");
            return;
        };
        let PluginKey::Clap { bundle, id } = desc.key.clone() else {
            unreachable!()
        };
        let r = PluginRef::Clap { bundle, id };
        let mut got = instantiate_plugin_ref(&r, 48_000.0, MAX_BLOCK).expect("clap via ref");
        assert!(
            got.handle.is_some(),
            "a CLAP plugin yields a handle to retain"
        );
        let mut peak = 0.0f32;
        for b in 0..40 {
            let mut l = vec![0.0f32; MAX_BLOCK];
            let mut rr = vec![0.0f32; MAX_BLOCK];
            let notes: &[NoteEvent] = if b == 0 {
                &[NoteEvent::On {
                    frame: 0,
                    pitch: 60,
                    velocity: 0.8,
                    channel: 0,
                }]
            } else {
                &[]
            };
            got.plugin.process(&mut l, &mut rr, notes);
            for s in l.iter().chain(rr.iter()) {
                peak = peak.max(s.abs());
            }
        }
        assert!(
            peak > 1e-4,
            "CLAP instrument '{}' via ref should be audible, peak={peak}",
            desc.name
        );
        drop(got.handle);
    }

    /// Round-trip a real CLAP plugin's state chunk through [`save_state`] /
    /// [`load_state`] (the `clap.state` extension), gated/skip-if-absent like the
    /// hosting test above. Proves the main-thread save/load path works against a
    /// real plugin: instantiate → `save_state` yields a chunk → loading that same
    /// chunk back into the plugin succeeds. Prefers Six Sines / Surge (which keep
    /// real internal state); skips cleanly if no installed plugin implements
    /// `clap.state`, so a CLAP-less or state-less CI run still passes.
    #[test]
    fn save_then_load_state_round_trips_on_a_real_plugin_if_present() {
        let _alone = crate::real_plugins::alone();
        let clap: Vec<PluginDesc> = scan()
            .into_iter()
            .filter(|d| matches!(d.key, PluginKey::Clap { .. }))
            .collect();
        if clap.is_empty() {
            eprintln!("no CLAP plugins installed — skipping state round-trip");
            return;
        }

        // Try each installed CLAP plugin (preferring known stateful instruments)
        // until one yields a savable chunk; many effects implement clap.state too.
        let mut ordered = clap.clone();
        ordered.sort_by_key(|d| match d.name.as_str() {
            "Six Sines" => 0,
            n if n.starts_with("Surge") => 1,
            _ => 2,
        });

        for desc in &ordered {
            let Ok(mut got) = instantiate(desc, 48_000.0, MAX_BLOCK) else {
                continue;
            };
            let Some(mut handle) = got.handle.take().and_then(PluginHandle::into_clap) else {
                continue;
            };

            let Some(chunk) = save_state(&mut handle) else {
                // plugin doesn't implement clap.state (or save failed) — try next
                continue;
            };
            assert!(
                !chunk.is_empty(),
                "CLAP plugin '{}' returned an empty state chunk",
                desc.name
            );
            // Loading the just-saved chunk back must succeed.
            assert!(
                load_state(&mut handle, &chunk),
                "CLAP plugin '{}' failed to load back its own state chunk",
                desc.name
            );
            // And re-saving after the reload should still yield a chunk (idempotent
            // enough for a prototype; we don't require byte-equality — plugins are
            // free to re-encode — only that the save/load handshake holds).
            assert!(
                save_state(&mut handle).is_some(),
                "CLAP plugin '{}' lost its state extension after a load",
                desc.name
            );
            eprintln!(
                "state round-trip OK on '{}' ({} bytes)",
                desc.name,
                chunk.len()
            );
            return;
        }

        eprintln!("no installed CLAP plugin implements clap.state — skipping");
    }

    /// The first CLAP plugin from `~/.clap` (preferring known param-rich ones)
    /// whose `clap.params` extension reports at least one parameter. Returns the
    /// instantiated halves; `None` if no installed plugin exposes params (so a
    /// CLAP-less / param-less CI run skips cleanly).
    fn first_clap_with_params() -> Option<(PluginDesc, Instantiated, ClapHandle)> {
        let mut clap: Vec<PluginDesc> = scan()
            .into_iter()
            .filter(|d| matches!(d.key, PluginKey::Clap { .. }))
            .collect();
        clap.sort_by_key(|d| match d.name.as_str() {
            "Six Sines" => 0,
            n if n.starts_with("Surge") => 1,
            _ => 2,
        });
        for desc in clap {
            let Ok(mut got) = instantiate(&desc, 48_000.0, MAX_BLOCK) else {
                continue;
            };
            let Some(mut handle) = got.handle.take().and_then(PluginHandle::into_clap) else {
                continue;
            };
            if handle.params().is_empty() {
                continue;
            }
            return Some((desc, got, handle));
        }
        None
    }

    /// `ClapHandle::params` enumerates a real plugin's parameters with sane
    /// metadata: a non-empty list, non-empty names, finite `min <= max`, and a
    /// default within `[min, max]`. Gated/skip-if-absent like the hosting tests.
    #[test]
    fn enumerates_real_clap_params_with_sane_ranges_if_present() {
        let _alone = crate::real_plugins::alone();
        let Some((desc, _got, mut handle)) = first_clap_with_params() else {
            eprintln!("no CLAP plugin with params installed — skipping enumeration");
            return;
        };
        let params = handle.params();
        assert!(
            !params.is_empty(),
            "'{}' should expose parameters",
            desc.name
        );
        for p in &params {
            assert!(
                !p.name.is_empty(),
                "'{}' param {} has an empty name",
                desc.name,
                p.id
            );
            assert!(
                p.min.is_finite() && p.max.is_finite(),
                "param '{}' has non-finite range",
                p.name
            );
            assert!(
                p.min <= p.max,
                "param '{}' has min {} > max {}",
                p.name,
                p.min,
                p.max
            );
            assert!(
                p.default >= p.min - 1e-3 && p.default <= p.max + 1e-3,
                "param '{}' default {} outside [{}, {}]",
                p.name,
                p.default,
                p.min,
                p.max
            );
        }
        eprintln!("enumerated {} params on '{}'", params.len(), desc.name);
    }

    /// Render energy of an instrument over a held note (mono, summed L²). Used to
    /// detect whether a parameter change actually altered the audio output.
    fn render_energy(plugin: &mut dyn Plugin, blocks: usize) -> f64 {
        let mut energy = 0.0f64;
        for b in 0..blocks {
            let mut l = vec![0.0f32; MAX_BLOCK];
            let mut r = vec![0.0f32; MAX_BLOCK];
            let notes: &[NoteEvent] = if b == 0 {
                &[NoteEvent::On {
                    frame: 0,
                    pitch: 60,
                    velocity: 0.9,
                    channel: 0,
                }]
            } else {
                &[]
            };
            plugin.process(&mut l, &mut r, notes);
            energy += l.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>();
        }
        energy
    }

    /// Setting a CLAP parameter changes the **rendered output** of a real plugin.
    ///
    /// This is the end-to-end proof that `set_param` (an enqueued `param_value`
    /// event, delivered on the next `process`) actually reaches the plugin's DSP:
    /// for an audible instrument we sweep each automatable, continuous parameter to
    /// its min and to its max, re-rendering a held note each time, and assert that
    /// at least one parameter makes the output energy differ measurably between its
    /// extremes. Gated/skip-if-absent; prefers Six Sines (audible on a bare note).
    #[test]
    fn setting_a_clap_param_changes_rendered_output_if_present() {
        let _alone = crate::real_plugins::alone();
        // Prefer a known-audible instrument so a bare note produces signal.
        let clap_insts: Vec<PluginDesc> = scan()
            .into_iter()
            .filter(|d| d.kind == PluginKind::Instrument && matches!(d.key, PluginKey::Clap { .. }))
            .collect();
        let desc = clap_insts.iter().find(|d| d.name == "Six Sines").cloned();
        let Some(desc) = desc else {
            eprintln!("no known-audible CLAP instrument (Six Sines) installed — skipping param-affects-audio");
            return;
        };

        let mut got = instantiate(&desc, 48_000.0, MAX_BLOCK).expect("instantiate instrument");
        let mut handle = got
            .handle
            .take()
            .and_then(PluginHandle::into_clap)
            .expect("clap instrument yields a handle");
        let params = handle.params();
        assert!(!params.is_empty(), "Six Sines should expose params");

        // Baseline: a bare note must be audible, else the test can't observe a
        // param's effect on the output.
        let base = render_energy(got.plugin.as_mut(), 24);
        assert!(
            base > 1e-7,
            "Six Sines should be audible on a bare note, energy={base}"
        );

        // Sweep continuous params to their extremes and look for a measurable
        // change. Skip stepped/enum params (a min/max swing may be a no-op patch
        // choice) and zero-width ranges. The plugin keeps the last value, so we
        // restore the default after each probe to avoid compounding changes.
        let mut observed_change = false;
        for p in &params {
            if p.stepped || (p.max - p.min).abs() < 1e-6 {
                continue;
            }
            got.plugin.set_param(p.id, p.min);
            let e_min = render_energy(got.plugin.as_mut(), 24);
            got.plugin.set_param(p.id, p.max);
            let e_max = render_energy(got.plugin.as_mut(), 24);
            got.plugin.set_param(p.id, p.default); // restore

            let rel = (e_min - e_max).abs() / (e_min.max(e_max).max(1e-12));
            if rel > 0.02 {
                eprintln!(
                    "param '{}' (id {}) changed output: min-energy={e_min:.3e} max-energy={e_max:.3e}",
                    p.name, p.id
                );
                observed_change = true;
                break;
            }
        }
        assert!(
            observed_change,
            "no continuous param of '{}' altered the rendered output via set_param",
            desc.name
        );
    }

    /// **The headless slice of GUI hosting**: the `clap.gui` host wiring
    /// instantiates fine against real plugins and reports GUI capability
    /// sanely, WITHOUT opening a window (a test may run with no display).
    ///
    /// What this proves:
    ///   * adding the gui/timer/posix-fd *host* extensions doesn't break real
    ///     plugin instantiation (covered broadly by the other gated tests too);
    ///   * `has_gui()` is callable and at least one installed plugin advertises a
    ///     GUI (most — Surge, Six Sines — do);
    ///   * a freshly-instantiated handle reports `gui_open()`/`gui_visible()`/
    ///     `gui_hidden_embedded()` all `false`, and `hide_gui()`/`show_gui()`/
    ///     `pump_gui()` are safe no-ops (return `false`) before any GUI is opened.
    ///
    /// What this cannot prove: that `open_gui` actually shows a window, that the
    /// plugin draws, or that the timer/fd pump drives a live UI — that takes a
    /// display and someone looking. We do NOT call `open_gui` here — creating an
    /// X11/Wayland window with no display could hang or abort.
    #[test]
    fn clap_gui_host_wiring_instantiates_and_reports_capability_if_present() {
        let _alone = crate::real_plugins::alone();
        let clap: Vec<PluginDesc> = scan()
            .into_iter()
            .filter(|d| matches!(d.key, PluginKey::Clap { .. }))
            .collect();
        if clap.is_empty() {
            eprintln!("no CLAP plugins installed — skipping GUI host-wiring test");
            return;
        }

        let mut any_with_gui = false;
        for desc in &clap {
            let Ok(mut got) = instantiate(desc, 48_000.0, MAX_BLOCK) else {
                continue;
            };
            let Some(mut handle) = got.handle.take().and_then(PluginHandle::into_clap) else {
                continue;
            };

            // Before opening anything: not created/visible/hidden, and the pump is
            // a quiet no-op. hide/show with no GUI are no-ops too — exercise that so
            // the hide-and-reuse state machine has at least headless coverage.
            assert!(
                !handle.gui_open(),
                "'{}' should report no created GUI initially",
                desc.name
            );
            assert!(
                !handle.gui_visible(),
                "'{}' should report no visible GUI initially",
                desc.name
            );
            assert!(
                !handle.gui_hidden_embedded(),
                "'{}' should report no hidden GUI initially",
                desc.name
            );
            assert!(!handle.hide_gui(), "hide with no GUI must be a no-op");
            assert!(!handle.show_gui(), "show with no GUI must be a no-op");
            assert!(!handle.pump_gui(), "pump with no GUI open must be a no-op",);

            if handle.has_gui() {
                any_with_gui = true;
                // `plan_gui` only *queries* clap.gui (get_preferred_api +
                // is_api_supported); it opens nothing, so it's safe with no display.
                // Real plugins must yield a usable plan (floating or embedded).
                match handle.plan_gui() {
                    Ok(plan) => eprintln!(
                        "'{}' GUI plan: api={:?} floating={}",
                        desc.name, plan.api, plan.floating
                    ),
                    Err(e) => eprintln!("'{}' has clap.gui but no usable plan: {e}", desc.name),
                }
            }
        }
        assert!(
            any_with_gui,
            "expected at least one installed CLAP plugin to advertise a GUI (Surge/Six Sines do)"
        );
    }

    // --- pure floating-vs-embedded selection (headless) ---------------------
    //
    // `negotiate_gui` is the one piece of the GUI open path that doesn't touch a
    // window, so it IS unit-testable: we feed it a fake `is_api_supported` probe
    // and assert which plan it picks. The windowing (set_parent/show/sizing) is
    // not headless-testable.

    #[test]
    fn negotiate_prefers_floating_when_supported() {
        // A plugin (Cardinal) that supports floating X11: must pick floating.
        let plan = negotiate_gui(None, |api, floating| api == GuiApiType::X11 && floating)
            .expect("a floating-capable plugin yields a plan");
        assert_eq!(
            plan,
            GuiPlan {
                api: GuiApiType::X11,
                floating: true
            }
        );
    }

    #[test]
    fn negotiate_falls_back_to_embedded_when_no_floating() {
        // A plugin (Surge XT / Six Sines) that only embeds on X11: must pick
        // embedded once floating is unavailable.
        let plan = negotiate_gui(None, |api, floating| api == GuiApiType::X11 && !floating)
            .expect("an embed-only plugin yields an embedded plan");
        assert_eq!(
            plan,
            GuiPlan {
                api: GuiApiType::X11,
                floating: false
            }
        );
    }

    #[test]
    fn negotiate_honors_preferred_api_and_floating_preference() {
        // The plugin prefers embedded X11 explicitly; even though floating is also
        // offered by the (fake) probe, an embed-only probe on the preferred API
        // still resolves to embedded. (We pick the API from the preference; the
        // floating decision is driven purely by `is_supported`.)
        let preferred = Some(GuiConfiguration {
            api_type: GuiApiType::X11,
            is_floating: false,
        });
        let plan = negotiate_gui(preferred, |_api, floating| !floating)
            .expect("preferred embedded API resolves");
        assert_eq!(
            plan,
            GuiPlan {
                api: GuiApiType::X11,
                floating: false
            }
        );
    }

    #[test]
    fn negotiate_wayland_embed_only_bails_with_clear_message() {
        // Wayland can't embed: an embed-only plugin on a Wayland-preferred host
        // must error clearly rather than silently dead-ending (X11/XWayland hint).
        let preferred = Some(GuiConfiguration {
            api_type: GuiApiType::WAYLAND,
            is_floating: false,
        });
        let err = negotiate_gui(preferred, |_api, floating| !floating).unwrap_err();
        assert!(
            err.to_lowercase().contains("wayland"),
            "message should name Wayland: {err}"
        );
    }

    #[test]
    fn negotiate_wayland_floating_is_allowed() {
        // Wayland *floating* is fine (only embedding is unsupported there).
        let preferred = Some(GuiConfiguration {
            api_type: GuiApiType::WAYLAND,
            is_floating: true,
        });
        let plan =
            negotiate_gui(preferred, |_api, floating| floating).expect("wayland floating ok");
        assert_eq!(
            plan,
            GuiPlan {
                api: GuiApiType::WAYLAND,
                floating: true
            }
        );
    }

    #[test]
    fn negotiate_errors_when_nothing_supported() {
        // A plugin that supports neither floating nor embedded on the chosen API.
        let err = negotiate_gui(
            Some(GuiConfiguration {
                api_type: GuiApiType::X11,
                is_floating: true,
            }),
            |_api, _floating| false,
        )
        .unwrap_err();
        assert!(
            err.contains("neither"),
            "message should explain neither path works: {err}"
        );
    }

    // --- CLAP side-chain via an aux input port (Fork B) ---------------------

    /// Re-instantiate `desc` just to read its [`PortLayout`] (how many input ports
    /// it has, and the aux port's width). Used by the side-chain test to find an
    /// effect that advertises a second (aux) input port. `None` if the bundle can't
    /// be loaded / the id isn't found.
    fn port_layout_of(desc: &PluginDesc) -> Option<PortLayout> {
        let PluginKey::Clap { bundle, id } = &desc.key else {
            return None;
        };
        let entry = unsafe { PluginEntry::load(bundle) }.ok()?;
        let entry: &'static PluginEntry = Box::leak(Box::new(entry));
        let host_info = HostInfo::new(
            "Applause",
            "Applause Audio",
            "https://applause.audio",
            "0.1",
        )
        .ok()?;
        let cid = CString::new(id.as_str()).ok()?;
        let mut instance = PluginInstance::<ApplauseHost>::new(
            |_| ApplauseShared::new(),
            |shared| ApplauseMainThread { shared },
            entry,
            &cid,
            &host_info,
        )
        .ok()?;
        Some(query_ports(&mut instance))
    }

    /// A built-in effect (no aux port) treats `set_sidechain` as a harmless no-op:
    /// it must not panic, and an effect with no aux input must render identically
    /// whether or not a detector was fed. This is the graceful-degradation contract
    /// the CLAP wrapper shares with built-ins that ignore the side-chain — and it
    /// needs no installed plugin, so it always runs.
    #[test]
    fn clap_wrapper_sidechain_is_a_noop_without_an_aux_port() {
        // A built-in `Gain` stands in for "an effect that ignores the side-chain":
        // feeding it a detector must not change its output. (The CLAP wrapper's own
        // no-op branch — an empty port — is exercised by the gated test below when an
        // aux-less CLAP effect is present; this guards the contract unconditionally.)
        let mut fx = applause_dsp::make(BuiltinId::Gain);
        fx.prepare(48_000.0, MAX_BLOCK);
        let input: Vec<f32> = (0..MAX_BLOCK)
            .map(|i| (i as f32 * 0.01).sin() * 0.5)
            .collect();

        let mut l0 = input.clone();
        let mut r0 = input.clone();
        fx.process(&mut l0, &mut r0, &[]);

        let mut l1 = input.clone();
        let mut r1 = input.clone();
        let detector = vec![0.9f32; MAX_BLOCK];
        fx.set_sidechain(&detector); // no-op for an aux-less effect
        fx.process(&mut l1, &mut r1, &[]);

        assert_eq!(
            l0, l1,
            "a side-chain on an aux-less effect must not alter output"
        );
        assert_eq!(
            r0, r1,
            "a side-chain on an aux-less effect must not alter output"
        );
    }

    /// Drive the **real CLAP** side-chain path against an installed effect that
    /// advertises a second (aux) input port (Surge XT Effects / Conduit Ring
    /// Modulator / BB Delay all do). Proves the wrapper honors `set_sidechain`:
    ///   * `set_sidechain` (RT-safe copy into the aux buffers) + `process` runs
    ///     without panicking and yields finite, bounded audio;
    ///   * the same holds across blocks where the detector is fed and blocks where
    ///     it isn't (the aux port falls back to silence — no stale-data panic);
    ///   * feeding a loud detector vs. silence is a stable code path either way.
    ///
    /// We do NOT assert the plugin *audibly* ducks/keys, because that depends on the
    /// plugin's patch (most come up with the side-chain routing off or at unity);
    /// the engine-side guarantee under test is that the host correctly *presents*
    /// the aux signal without crashing or producing NaNs. Gated/skip-if-absent like
    /// the other real-plugin tests, so a CLAP-less CI run still passes.
    #[test]
    fn clap_effect_with_aux_port_honors_sidechain_if_present() {
        let _alone = crate::real_plugins::alone();
        let clap_fx: Vec<PluginDesc> = scan()
            .into_iter()
            .filter(|d| d.kind == PluginKind::Effect && matches!(d.key, PluginKey::Clap { .. }))
            .collect();

        // Pick the first effect that actually has a second input port.
        let aux = clap_fx.iter().find(|d| {
            port_layout_of(d)
                .map(|p| p.inputs.len() > 1)
                .unwrap_or(false)
        });
        let Some(desc) = aux else {
            eprintln!(
                "no installed CLAP effect advertises an aux input port — skipping side-chain"
            );
            return;
        };
        eprintln!("side-chain test target: '{}'", desc.name);

        let mut got = instantiate(desc, 48_000.0, MAX_BLOCK).expect("instantiate aux-port effect");

        // A simple deterministic main signal + a loud mono detector.
        let main: Vec<f32> = (0..MAX_BLOCK)
            .map(|i| (i as f32 * 0.013).sin() * 0.4)
            .collect();
        let detector: Vec<f32> = (0..MAX_BLOCK)
            .map(|i| (i as f32 * 0.05).sin() * 0.95)
            .collect();

        let mut finite_energy = 0.0f64;
        for b in 0..32 {
            let mut l = main.clone();
            let mut r = main.clone();
            // Feed the side-chain on alternating blocks to exercise both the
            // active (keyed) and inactive (silent-aux) paths.
            if b % 2 == 0 {
                got.plugin.set_sidechain(&detector);
            }
            got.plugin.process(&mut l, &mut r, &[]);
            for s in l.iter().chain(r.iter()) {
                assert!(
                    s.is_finite(),
                    "'{}' produced a non-finite sample with side-chain",
                    desc.name
                );
                finite_energy += (*s as f64) * (*s as f64);
            }
        }
        // The effect should pass *something* through (it's fed a real main signal);
        // a totally silent output would suggest the aux port displaced the main.
        assert!(
            finite_energy > 1e-9,
            "'{}' went silent under side-chain — the aux port may have displaced the main input",
            desc.name
        );
        drop(got.handle);
    }

    /// Surge XT has three outputs, Cardinal four of each, and Shortcircuit XT
    /// twenty-one, which ended the program when it was handed the first only.
    #[test]
    fn a_plugin_with_ports_we_have_no_use_for_still_gets_them() {
        let _alone = crate::real_plugins::alone();
        for desc in scan() {
            let Some(ports) = port_layout_of(&desc) else {
                continue;
            };
            let spare = ports.outputs.len() > 1 || ports.inputs.len() > 2;
            let unused = desc.kind == PluginKind::Instrument && !ports.inputs.is_empty();
            if !spare && !unused {
                continue;
            }
            eprintln!("{}: {:?} {:?}", desc.name, ports.inputs, ports.outputs);
            let mut got = instantiate(&desc, 48_000.0, 256).expect("instantiates");
            for _ in 0..20 {
                // Shorter than the longest, as a sound card may ask for.
                let (mut l, mut r) = ([0.1; 200], [0.1; 200]);
                got.plugin.process(&mut l, &mut r, &[]);
                assert!(l.iter().chain(&r).all(|s| s.is_finite()), "{}", desc.name);
            }
        }
    }

    /// Cardinal first, if it is here: it ends the program when it is let go of
    /// in the wrong order.
    #[test]
    fn a_plugin_nobody_has_any_more_is_destroyed() {
        use crate::ending::tests::{left, settle};
        let _alone = crate::real_plugins::alone();
        let mut found = scan();
        found.retain(|d| matches!(d.key, PluginKey::Clap { .. }));
        found.sort_by_key(|d| !d.name.contains("Cardinal"));
        for desc in found.iter().take(4) {
            let before = left();
            let mut made = 0;
            for _ in 0..3 {
                let Ok(mut got) = instantiate(desc, 48_000.0, 256) else {
                    break;
                };
                made += 1;
                let (mut l, mut r) = ([0.1; 200], [0.1; 200]);
                got.plugin.process(&mut l, &mut r, &[]);
                // As when it is removed: the session's half, and then the
                // engine's on a thread of its own.
                drop(got.handle);
                let plugin = got.plugin;
                std::thread::spawn(|| drop(plugin)).join().unwrap();
            }
            assert_eq!(left() - before, made);
            settle();
            let waiting = left() - before;
            eprintln!("{}: {waiting} of {made} left", desc.name);
            assert!(waiting <= 1, "{}: only the last one waits", desc.name);
        }
    }

    /// A plugin that is not there: what the host makes is the same, and
    /// nobody reads it.
    fn not_there() -> ClapPlugin {
        ClapPlugin {
            proc: Proc::Poisoned,
            kind: PluginKind::Instrument,
            name: String::new(),
            use_midi: false,
            inputs: Ports::new(Vec::new(), MAX_BLOCK),
            outputs: Ports::new(vec![2], MAX_BLOCK),
            outs: Vec::new(),
            keyed: false,
            in_events: EventBuffer::with_capacity(PARAM_EVENT_CAPACITY + 256),
            out_events: EventBuffer::with_capacity(256),
            param_changes: Moves::for_params(&[]),
            param_edits: Moves::for_params(&[]),
            cookies: Vec::new(),
            held: Held::default(),
            pending_all_off: false,
            steady: 0,
            song: Told::new(),
            sample_rate: 48_000.0,
            latency: 0,
            _half: Half::default(),
        }
    }

    /// The queue, against a plugin that is not there. `clap_input_events` has
    /// to be in order of time, and a plugin that splits its block at each
    /// event counts on it.
    #[test]
    fn the_event_queue_is_in_order_of_time_and_costs_no_allocation() {
        let mut plugin = not_there();
        let at = |frame| SongPosition {
            frame,
            playing: true,
            recording: false,
            sample: i64::from(frame),
            beat: 0.0,
            tempo: 120.0,
            meter: (4, 4),
            bar: 0,
            bar_start: 0.0,
            looping: None,
        };
        let on = |frame| NoteEvent::On {
            frame,
            pitch: 60,
            velocity: 1.0,
            channel: 0,
        };
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        let (song, notes) = (
            [at(0), at(40), at(100), at(200)],
            [on(10), on(100), on(150)],
        );
        let (_, report) = applause_rt::alloc::count_allocs(|| {
            plugin.set_param(3, 0.5);
            plugin.set_song(&song);
            plugin.process(&mut l, &mut r, &notes);
        });
        assert_eq!(report.count, 0, "{report}");
        let queue = |plugin: &ClapPlugin| -> Vec<(u32, bool)> {
            let events = plugin.in_events.iter();
            events
                .map(|e| (e.header().time(), e.as_event::<TransportEvent>().is_some()))
                .collect()
        };
        assert_eq!(
            queue(&plugin),
            [
                (0, false), // the parameter
                (10, false),
                (40, true),
                (100, true), // before the note it is to be heard by
                (100, false),
                (150, false),
                (200, true),
            ]
        );
        // What was said was said about one block.
        plugin.process(&mut l, &mut r, &[]);
        assert_eq!(queue(&plugin), []);
    }

    /// A note is on its own channel, and a controller, which is the track's, on
    /// every channel that has had one: also on one that has its first after the
    /// controller was moved.
    #[test]
    fn notes_keep_their_channels_and_controllers_are_on_all_of_them() {
        let mut plugin = not_there();
        let (mut l, mut r) = ([0.0; 64], [0.0; 64]);
        let on = |frame, channel| NoteEvent::On {
            frame,
            pitch: 60,
            velocity: 1.0,
            channel,
        };
        let off = |frame, channel| NoteEvent::Off {
            frame,
            pitch: 60,
            channel,
        };
        let wheel = |frame, value| NoteEvent::Cc {
            frame,
            controller: 1,
            value,
            channel: applause_plugin::EVERY_CHANNEL,
        };
        let played = [on(0, 0), wheel(1, 5), on(2, 9), wheel(3, 6), off(4, 0)];
        plugin.process(&mut l, &mut r, &played);
        let said = |plugin: &ClapPlugin| -> Vec<String> {
            let events = plugin.in_events.iter();
            let one = events.map(|e| {
                if let Some(on) = e.as_event::<NoteOnEvent>() {
                    format!("on {:?}", on.channel())
                } else if let Some(off) = e.as_event::<NoteOffEvent>() {
                    format!("off {:?}", off.channel())
                } else {
                    format!("{:?}", e.as_event::<MidiEvent>().map(|m| m.data()))
                }
            });
            one.collect()
        };
        assert_eq!(
            said(&plugin),
            [
                "on Specific(0)",
                "Some([176, 1, 5])",
                "Some([185, 1, 5])",
                "on Specific(9)",
                "Some([176, 1, 6])",
                "Some([185, 1, 6])",
                "off Specific(0)",
            ]
        );
        plugin.all_notes_off();
        plugin.process(&mut l, &mut r, &[]);
        assert_eq!(said(&plugin), ["off Specific(9)"]);
    }

    /// Stop and a locate let up what the plugin was told is down: each strike
    /// of a key, and a pedal, which would hold every note played afterwards
    /// wherever the song is started again.
    #[test]
    fn all_notes_off_lets_up_each_strike_and_the_pedal() {
        let mut plugin = not_there();
        let (mut l, mut r) = ([0.0; 64], [0.0; 64]);
        let on = |frame| NoteEvent::On {
            frame,
            pitch: 60,
            velocity: 1.0,
            channel: 0,
        };
        let pedal = NoteEvent::Cc {
            frame: 3,
            controller: 64,
            value: 127,
            channel: 0,
        };
        let off = NoteEvent::Off {
            frame: 4,
            pitch: 60,
            channel: 0,
        };
        plugin.process(&mut l, &mut r, &[on(1), on(2), pedal, off]);
        plugin.all_notes_off();
        plugin.process(&mut l, &mut r, &[]);
        let said: Vec<String> = (plugin.in_events.iter())
            .map(
                |e| match (e.as_event::<MidiEvent>(), e.as_event::<NoteOffEvent>()) {
                    (Some(midi), _) => format!("{:?}", midi.data()),
                    (_, Some(off)) => format!("off {:?}", off.key()),
                    _ => "something else".to_string(),
                },
            )
            .collect();
        assert_eq!(said, ["[176, 64, 0]", "off Specific(60)"]);
    }
}

#[cfg(test)]
#[path = "clap_stand_in.rs"]
pub(crate) mod stand_in;
