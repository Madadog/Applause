//! LV2 plugin-GUI hosting: the `X11UI` widget type, embedded into a
//! host-provided X11 window.
//!
//! livi/lilv only host the DSP side, so the UI half is hand-rolled against the
//! (small, ABI-stable) LV2 UI C API: discover a plugin's `ui:X11UI` via lilv,
//! `dlopen` the UI binary, look up its `lv2ui_descriptor`, and instantiate it
//! with the host features an X11 UI needs — `ui:parent` (the host window id),
//! `urid:map`/`unmap`, `ui:resize`, `ui:portMap`, `ui:idleInterface` and an
//! empty `options:options` block. The UI paints itself into a child of the
//! parent window; the host pumps `idle()` once per frame.
//!
//! Traffic, all of it over the wire in [`crate::lv2_link`] except the editor's
//! own knobs:
//!   * UI → host, a control port (`write_function` protocol 0): queued for the
//!     session to drain into its regular param path — that both updates the
//!     model (LV2 state persistence) and reaches the audio-thread instance.
//!   * UI → plugin, an atom (`atom:eventTransfer`): straight to the plugin's
//!     input port, in its next block. This is how a plugin hears that its
//!     editor is open, and many draw nothing until they do.
//!   * plugin → UI, every pump: each control port that moved, outputs (the
//!     meters) and inputs (a knob an automation lane is turning), then each
//!     atom the plugin wrote to any atom output. Sent whether or not the UI
//!     asked with `ui:portNotification`: the ports hosts send by default are
//!     the control ones, and for atoms a UI ignores what it does not know.
//!     `ui:peakProtocol` (the host metering an audio port for the UI) is not
//!     offered.
//!
//! A knob turned in the UI comes back from the plugin a moment later; see
//! [`Shown`] for why it is not told.
//!
//! Some UIs read the running plugin itself, through `instance-access` and
//! `data-access`. One that says so is lent the instance for as long as it is
//! open; see [`crate::lv2_lent`] for why that is safe.
//!
//! UIs whose required features we don't provide refuse to instantiate; that
//! surfaces as a clean error. Like every other host module, teardown is
//! deliberately leaky: UI libraries are never `dlclose`d.
//!
//! Everything here is main-thread; [`Lv2UiHandle`] is `!Send` by construction
//! (raw pointers).

#![allow(non_camel_case_types)]

use std::any::Any;
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use crate::ending::Remains;
use crate::lv2_host;
use crate::lv2_lent::{Desk, ExtensionData, Loan};
use crate::lv2_link::UiEnd;
use crate::mirror::Shown;

/// What we say `ui:updateRate` is: an open editor is pumped once a frame, and
/// 60 is the least a display usually runs at.
const UPDATE_RATE: f32 = 60.0;

/// Cap on UI-originated control writes buffered between pumps.
const UI_WRITE_CAPACITY: usize = 4096;

const INSTANCE_ACCESS: &str = "http://lv2plug.in/ns/ext/instance-access";
const DATA_ACCESS: &str = "http://lv2plug.in/ns/ext/data-access";
const X11UI_CLASS: &str = "http://lv2plug.in/ns/extensions/ui#X11UI";

// ---------------------------------------------------------------------------
// LV2 UI C ABI (hand-declared — lv2/ui/ui.h, urid/urid.h, options/options.h)
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
struct LV2Feature {
    uri: *const c_char,
    data: *mut c_void,
}

type LV2UI_Handle = *mut c_void;
type LV2UI_Widget = *mut c_void;
type LV2UI_Controller = *mut c_void;
type LV2UI_Write_Function = unsafe extern "C" fn(LV2UI_Controller, u32, u32, u32, *const c_void);

#[repr(C)]
struct LV2UI_Descriptor {
    uri: *const c_char,
    instantiate: unsafe extern "C" fn(
        descriptor: *const LV2UI_Descriptor,
        plugin_uri: *const c_char,
        bundle_path: *const c_char,
        write_function: LV2UI_Write_Function,
        controller: LV2UI_Controller,
        widget: *mut LV2UI_Widget,
        features: *const *const LV2Feature,
    ) -> LV2UI_Handle,
    cleanup: unsafe extern "C" fn(LV2UI_Handle),
    port_event: Option<unsafe extern "C" fn(LV2UI_Handle, u32, u32, u32, *const c_void)>,
    extension_data: Option<unsafe extern "C" fn(*const c_char) -> *const c_void>,
}

type DescriptorFn = unsafe extern "C" fn(u32) -> *const LV2UI_Descriptor;

#[repr(C)]
struct LV2UI_Idle_Interface {
    idle: unsafe extern "C" fn(LV2UI_Handle) -> i32,
}

#[repr(C)]
struct LV2UI_Resize {
    handle: *mut c_void,
    ui_resize: unsafe extern "C" fn(*mut c_void, i32, i32) -> i32,
}

#[repr(C)]
struct LV2UI_Port_Map {
    handle: *mut c_void,
    port_index: unsafe extern "C" fn(*mut c_void, *const c_char) -> u32,
}

#[repr(C)]
struct LV2_Extension_Data_Feature {
    data_access: Option<ExtensionData>,
}

#[repr(C)]
struct LV2_URID_Map {
    handle: *mut c_void,
    map: unsafe extern "C" fn(*mut c_void, *const c_char) -> u32,
}

#[repr(C)]
struct LV2_URID_Unmap {
    handle: *mut c_void,
    unmap: unsafe extern "C" fn(*mut c_void, u32) -> *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LV2_Options_Option {
    context: u32,
    subject: u32,
    key: u32,
    size: u32,
    type_: u32,
    value: *const c_void,
}

// ---------------------------------------------------------------------------
// URIDs
// ---------------------------------------------------------------------------
//
// The instance's own registry, not one for UIs: an atom that crosses between
// the two carries these numbers in it.

unsafe extern "C" fn urid_map_fn(_handle: *mut c_void, uri: *const c_char) -> u32 {
    if uri.is_null() {
        return 0;
    }
    lv2_host::urid(CStr::from_ptr(uri))
}

unsafe extern "C" fn urid_unmap_fn(_handle: *mut c_void, urid: u32) -> *const c_char {
    lv2_host::uri_of(urid)
}

// ---------------------------------------------------------------------------
// library cache (dlopen once per binary, leak — never dlclose)
// ---------------------------------------------------------------------------

fn lib_cache() -> &'static Mutex<HashMap<PathBuf, &'static libloading::Library>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, &'static libloading::Library>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Load a plugin's or an editor's binary, for good.
///
/// Never unloading is what the other two formats do as well. A binary may leave
/// a thread a destructor to run as it ends (the x42 ones do), and if the code is
/// gone by then the program goes with it.
///
/// Everything it needs is looked up here, as lilv does for the plugins. Left to
/// the first call, which is the usual way, a function that is nowhere to be
/// found ends the program, with an editor half open.
pub(crate) fn load_lib(path: &Path) -> Result<&'static libloading::Library, String> {
    use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};
    let mut cache = lib_cache().lock().unwrap();
    if let Some(lib) = cache.get(path) {
        return Ok(lib);
    }
    // SAFETY: running third-party library constructors; trusted install dirs
    // (same trust the DSP side already extends).
    let lib = unsafe { Library::open(Some(path), RTLD_NOW | RTLD_LOCAL) }
        .map_err(|e| format!("it will not load: {e}"))?;
    let lib: &'static libloading::Library = Box::leak(Box::new(lib.into()));
    cache.insert(path.to_path_buf(), lib);
    Ok(lib)
}

// ---------------------------------------------------------------------------
// discovery
// ---------------------------------------------------------------------------

/// An X11 UI a plugin advertises: its URI plus where its code lives.
pub struct UiInfo {
    pub ui_uri: String,
    pub binary: PathBuf,
    pub bundle: PathBuf,
    /// It asks for the running plugin, and not only for its ports.
    pub wants_plugin: bool,
}

/// The plugin's `ui:X11UI`, if it declares one with a resolvable binary.
/// Builds the lilv world on first use (shared with the DSP host).
pub fn x11_ui_for(plugin_uri: &str) -> Option<UiInfo> {
    let world = lv2_host::livi_world();
    let plugin = world.plugin_by_uri(plugin_uri)?;
    let raw = plugin.raw();
    let x11 = world.raw().new_uri(X11UI_CLASS);
    let uis = raw.uis()?;
    for ui in uis.iter() {
        if !ui.is_a(&x11) {
            continue;
        }
        let ui_uri = ui.uri().as_uri()?.to_string();
        let binary = PathBuf::from(ui.binary_uri()?.path()?.1);
        let bundle = PathBuf::from(ui.bundle_uri()?.path()?.1);
        if binary.exists() {
            return Some(UiInfo {
                wants_plugin: wants_plugin(&ui_uri),
                ui_uri,
                binary,
                bundle,
            });
        }
    }
    None
}

/// Whether the UI at `ui` says that it needs the running plugin, or would like
/// it.
fn wants_plugin(ui: &str) -> bool {
    let world = lv2_host::livi_world().raw();
    let ui = world.new_uri(ui);
    ["requiredFeature", "optionalFeature"].iter().any(|asks| {
        let asks = world.new_uri(&format!("http://lv2plug.in/ns/lv2core#{asks}"));
        [INSTANCE_ACCESS, DATA_ACCESS].iter().any(|feature| {
            let feature = world.new_uri(feature);
            world.ask(Some(&ui), Some(&asks), Some(&feature))
        })
    })
}

/// Whether there is an editor here to open, or why not.
pub fn x11_ui_home(plugin_uri: &str) -> Result<(), String> {
    match x11_ui_for(plugin_uri) {
        Some(_) => Ok(()),
        None => Err("this plugin has no X11 editor".into()),
    }
}

// ---------------------------------------------------------------------------
// the host-side controller + feature callbacks
// ---------------------------------------------------------------------------

/// The `controller` pointer handed to the UI — collects everything the UI
/// calls back with. Boxed so its address is stable for the UI's lifetime.
struct UiController {
    /// Protocol-0 control writes from the UI: (overall port index, value) —
    /// port indices are exactly our LV2 param ids.
    writes: Mutex<Vec<(u32, f32)>>,
    /// Latest `ui:resize` request (physical pixels).
    resize: Mutex<Option<(u32, u32)>>,
    /// Port symbol → overall index, backing the `ui:portMap` feature.
    ports: HashMap<CString, u32>,
    /// The wire to the running plugin.
    link: Arc<UiEnd>,
    /// What the UI shows for each control port.
    shown: Mutex<Shown>,
    /// The port the UI is being told about right now, if any.
    telling: AtomicU32,
    /// URIDs of the two protocols a UI may write with, besides 0.
    float_protocol: u32,
    event_transfer: u32,
}

/// No port: what [`UiController::telling`] holds between calls.
const NOBODY: u32 = u32::MAX;

impl UiController {
    fn new(ports: HashMap<CString, u32>, link: Arc<UiEnd>) -> Self {
        Self {
            writes: Mutex::default(),
            resize: Mutex::default(),
            ports,
            link,
            shown: Mutex::default(),
            telling: AtomicU32::new(NOBODY),
            float_protocol: lv2_host::urid(c"http://lv2plug.in/ns/extensions/ui#floatProtocol"),
            event_transfer: lv2_host::urid(c"http://lv2plug.in/ns/ext/atom#eventTransfer"),
        }
    }

    fn wrote_control(&self, port: u32, value: f32) {
        // Some UIs answer being told of a value by writing it. That is not a
        // hand on the knob, and taken for one it would be an edit a frame for
        // as long as an automation lane plays.
        if self.telling.load(Ordering::Relaxed) == port {
            return;
        }
        let moved = (self.shown.lock().unwrap()).moved(port, value as f64, Instant::now());
        if !moved {
            return;
        }
        let mut writes = self.writes.lock().unwrap();
        if writes.len() < UI_WRITE_CAPACITY {
            writes.push((port, value));
        }
    }
}

unsafe extern "C" fn write_fn(
    controller: LV2UI_Controller,
    port_index: u32,
    buffer_size: u32,
    format: u32,
    buffer: *const c_void,
) {
    if controller.is_null() || buffer.is_null() {
        return;
    }
    let ctl = &*(controller as *const UiController);
    if format == 0 || format == ctl.float_protocol {
        if buffer_size == 4 {
            ctl.wrote_control(port_index, (buffer as *const f32).read_unaligned());
        }
    } else if format == ctl.event_transfer {
        let atom = std::slice::from_raw_parts(buffer as *const u8, buffer_size as usize);
        ctl.link.write(port_index, atom);
    }
}

unsafe extern "C" fn resize_fn(handle: *mut c_void, width: i32, height: i32) -> i32 {
    if handle.is_null() {
        return 1;
    }
    let ctl = &*(handle as *const UiController);
    *ctl.resize.lock().unwrap() = Some((width.max(1) as u32, height.max(1) as u32));
    0
}

const LV2UI_INVALID_PORT_INDEX: u32 = u32::MAX;

unsafe extern "C" fn port_index_fn(handle: *mut c_void, symbol: *const c_char) -> u32 {
    if handle.is_null() || symbol.is_null() {
        return LV2UI_INVALID_PORT_INDEX;
    }
    let ctl = &*(handle as *const UiController);
    ctl.ports
        .get(CStr::from_ptr(symbol))
        .copied()
        .unwrap_or(LV2UI_INVALID_PORT_INDEX)
}

/// The per-open feature structs; addresses must outlive the UI, so the whole
/// block lives in one `Box` inside the handle.
struct FeatureBlock {
    urid_map: LV2_URID_Map,
    urid_unmap: LV2_URID_Unmap,
    resize: LV2UI_Resize,
    port_map: LV2UI_Port_Map,
    /// What `options` points at: the sample rate, and how often we pump.
    values: [f32; 2],
    /// Zero-terminated.
    options: [LV2_Options_Option; 3],
    data_access: LV2_Extension_Data_Feature,
    /// The last two are the plugin itself, for an editor it is lent to.
    features: [LV2Feature; 9],
    /// `features` as the null-terminated pointer array the C API wants.
    ptrs: [*const LV2Feature; 10],
}

// ---------------------------------------------------------------------------
// the open UI
// ---------------------------------------------------------------------------

/// A live X11 plugin UI, embedded in a host window. Main-thread only (`!Send`
/// via its raw pointers); close it before its parent window is destroyed.
pub struct Lv2UiHandle {
    desc: *const LV2UI_Descriptor,
    handle: LV2UI_Handle,
    idle: Option<*const LV2UI_Idle_Interface>,
    ctl: Box<UiController>,
    _features: Box<FeatureBlock>,
    /// The instance, if the UI was given its address. Given back after the UI
    /// is gone, and no sooner.
    loan: Option<Box<dyn Any>>,
    /// Where an atom sits while the UI reads it.
    scratch: Vec<u64>,
    closed: bool,
}

impl Lv2UiHandle {
    /// One idle tick (call each frame): tell the UI what the plugin has been
    /// doing, then let it draw. Returns `true` when the UI reports it wants to
    /// close (nonzero from `idle()`).
    pub fn idle(&mut self) -> bool {
        if self.closed {
            return true;
        }
        self.catch_up();
        match self.idle {
            // SAFETY: iface + handle valid while !closed; main thread.
            Some(iface) => unsafe { ((*iface).idle)(self.handle) != 0 },
            None => false,
        }
    }

    /// Everything the plugin has said since the last tick.
    fn catch_up(&mut self) {
        let now = Instant::now();
        let mut news = Vec::new();
        {
            let mut shown = self.ctl.shown.lock().unwrap();
            self.ctl.link.levels(|port, value| {
                if shown.heard(port, value, now) {
                    news.push((port, value));
                }
            });
            shown.settle(now, |port, value| news.push((port, value)));
        }
        // With the lock released: a UI may write from inside `port_event`.
        for (port, value) in news {
            self.tell(port, value as f32);
        }
        // SAFETY: descriptor + handle valid while !closed; main thread.
        let Some(port_event) = (unsafe { (*self.desc).port_event }) else {
            return;
        };
        let (handle, transfer) = (self.handle, self.ctl.event_transfer);
        self.ctl.link.atoms(&mut self.scratch, |port, atom| {
            // SAFETY: as above; `atom` is a whole, aligned `LV2_Atom` of the
            // size given, which is the `atom:eventTransfer` payload.
            unsafe {
                port_event(
                    handle,
                    port,
                    atom.len() as u32,
                    transfer,
                    atom.as_ptr().cast(),
                )
            }
        });
    }

    /// Drain the UI's control writes: (port index = param id, value).
    pub fn take_writes(&mut self) -> Vec<(u32, f32)> {
        std::mem::take(&mut *self.ctl.writes.lock().unwrap())
    }

    /// Drain the UI's latest `ui:resize` request for its host window.
    pub fn take_requested_resize(&mut self) -> Option<(u32, u32)> {
        self.ctl.resize.lock().unwrap().take()
    }

    /// The host moved a control: show it, unless the UI already does. E.g. the
    /// initial patch at open, or an undo.
    pub fn push_param(&mut self, port: u32, value: f32) {
        let told = (self.ctl.shown.lock().unwrap()).told(port, value as f64, Instant::now());
        if told {
            self.tell(port, value);
        }
    }

    /// One protocol-0 `port_event`.
    fn tell(&mut self, port: u32, value: f32) {
        if self.closed {
            return;
        }
        self.ctl.telling.store(port, Ordering::Relaxed);
        // SAFETY: descriptor + handle valid while !closed; protocol 0 payload
        // is a 4-byte float; main thread.
        unsafe {
            if let Some(pe) = (*self.desc).port_event {
                pe(
                    self.handle,
                    port,
                    4,
                    0,
                    &value as *const f32 as *const c_void,
                );
            }
        }
        self.ctl.telling.store(NOBODY, Ordering::Relaxed);
    }

    /// Destroy the UI (idempotent). Must run before the parent X11 window
    /// dies, or the UI's child window teardown hits a dead parent.
    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        // SAFETY: single cleanup call on the main thread, then never touched.
        unsafe { ((*self.desc).cleanup)(self.handle) };
        // After it, not before: a UI's last act is often to tell the plugin
        // that it is closing.
        self.ctl.link.close();
        // Last: if the engine has let go of the plugin, this is its end.
        self.loan = None;
    }
}

impl Drop for Lv2UiHandle {
    fn drop(&mut self) {
        self.close();
    }
}

/// Instantiate `plugin_uri`'s X11 UI into `x11_parent` and seed it with
/// `initial` (param id, value) pairs. Returns the handle plus the size the UI
/// requested during instantiation, if any (X11UIs size themselves via
/// `ui:resize` while coming up).
///
/// # Safety
///
/// `x11_parent` must be a valid, live X11 window id; it must outlive the UI
/// (call [`Lv2UiHandle::close`] before destroying the window). Runs
/// third-party UI code on the calling (main) thread.
pub(crate) unsafe fn open_x11_ui(
    plugin_uri: &str,
    x11_parent: std::os::raw::c_ulong,
    initial: &[(u32, f32)],
    link: &Arc<UiEnd>,
    desk: &Arc<Desk<livi::Instance>>,
) -> Result<(Lv2UiHandle, Option<(u32, u32)>), String> {
    x11_ui_home(plugin_uri)?;
    let info =
        x11_ui_for(plugin_uri).ok_or_else(|| format!("{plugin_uri} has no X11 UI installed"))?;
    let lib = load_lib(&info.binary)?;
    let get: libloading::Symbol<DescriptorFn> = lib
        .get(b"lv2ui_descriptor\0")
        .map_err(|e| format!("{:?} has no lv2ui_descriptor: {e}", info.binary))?;

    let want = CString::new(info.ui_uri.as_str()).map_err(|_| "NUL in UI uri")?;
    let mut desc: *const LV2UI_Descriptor = std::ptr::null();
    for i in 0.. {
        let d = get(i);
        if d.is_null() {
            break;
        }
        if CStr::from_ptr((*d).uri) == want.as_c_str() {
            desc = d;
            break;
        }
    }
    if desc.is_null() {
        return Err(format!(
            "descriptor {} not found in {:?}",
            info.ui_uri, info.binary
        ));
    }

    // Port symbol → overall index for `ui:portMap`.
    let ports = lv2_host::livi_world()
        .plugin_by_uri(plugin_uri)
        .map(|p| {
            p.ports()
                .enumerate()
                .filter_map(|(i, port)| {
                    CString::new(port.symbol.as_str())
                        .ok()
                        .map(|s| (s, i as u32))
                })
                .collect()
        })
        .unwrap_or_default();

    let loan = match info.wants_plugin {
        true => Some(desk.lend().ok_or("the plugin is not running")?),
        false => None,
    };
    instantiate(
        desc, &info, plugin_uri, x11_parent, initial, ports, link, loan,
    )
}

/// Build the UI `desc` describes and seed it.
///
/// # Safety
///
/// As [`open_x11_ui`], and `desc` must stay good for the life of the process.
#[allow(clippy::too_many_arguments)]
unsafe fn instantiate<T: Remains + 'static>(
    desc: *const LV2UI_Descriptor,
    info: &UiInfo,
    plugin_uri: &str,
    x11_parent: std::os::raw::c_ulong,
    initial: &[(u32, f32)],
    ports: HashMap<CString, u32>,
    link: &Arc<UiEnd>,
    loan: Option<Loan<T>>,
) -> Result<(Lv2UiHandle, Option<(u32, u32)>), String> {
    let ctl = Box::new(UiController::new(ports, Arc::clone(link)));
    let ctl_ptr = &*ctl as *const UiController as *mut c_void;

    let mut feat = Box::new(FeatureBlock {
        urid_map: LV2_URID_Map {
            handle: std::ptr::null_mut(),
            map: urid_map_fn,
        },
        urid_unmap: LV2_URID_Unmap {
            handle: std::ptr::null_mut(),
            unmap: urid_unmap_fn,
        },
        resize: LV2UI_Resize {
            handle: ctl_ptr,
            ui_resize: resize_fn,
        },
        port_map: LV2UI_Port_Map {
            handle: ctl_ptr,
            port_index: port_index_fn,
        },
        values: [link.sample_rate, UPDATE_RATE],
        options: [LV2_Options_Option {
            context: 0,
            subject: 0,
            key: 0,
            size: 0,
            type_: 0,
            value: std::ptr::null(),
        }; 3],
        features: [LV2Feature {
            uri: std::ptr::null(),
            data: std::ptr::null_mut(),
        }; 9],
        ptrs: [std::ptr::null(); 10],
        data_access: LV2_Extension_Data_Feature {
            data_access: loan.as_ref().and_then(|l| l.address().extension_data),
        },
    });
    let float = lv2_host::urid(c"http://lv2plug.in/ns/ext/atom#Float");
    for (i, key) in [
        c"http://lv2plug.in/ns/ext/parameters#sampleRate",
        c"http://lv2plug.in/ns/extensions/ui#updateRate",
    ]
    .into_iter()
    .enumerate()
    {
        feat.options[i] = LV2_Options_Option {
            key: lv2_host::urid(key),
            size: 4,
            type_: float,
            value: (&feat.values[i] as *const f32).cast(),
            ..feat.options[i]
        };
    }
    feat.features = [
        LV2Feature {
            uri: c"http://lv2plug.in/ns/extensions/ui#parent".as_ptr(),
            data: x11_parent as *mut c_void,
        },
        LV2Feature {
            uri: c"http://lv2plug.in/ns/ext/urid#map".as_ptr(),
            data: &mut feat.urid_map as *mut LV2_URID_Map as *mut c_void,
        },
        LV2Feature {
            uri: c"http://lv2plug.in/ns/ext/urid#unmap".as_ptr(),
            data: &mut feat.urid_unmap as *mut LV2_URID_Unmap as *mut c_void,
        },
        LV2Feature {
            uri: c"http://lv2plug.in/ns/extensions/ui#resize".as_ptr(),
            data: &mut feat.resize as *mut LV2UI_Resize as *mut c_void,
        },
        LV2Feature {
            uri: c"http://lv2plug.in/ns/extensions/ui#portMap".as_ptr(),
            data: &mut feat.port_map as *mut LV2UI_Port_Map as *mut c_void,
        },
        LV2Feature {
            uri: c"http://lv2plug.in/ns/extensions/ui#idleInterface".as_ptr(),
            data: std::ptr::null_mut(),
        },
        LV2Feature {
            uri: c"http://lv2plug.in/ns/ext/options#options".as_ptr(),
            data: feat.options.as_ptr() as *mut c_void,
        },
        LV2Feature {
            uri: c"http://lv2plug.in/ns/ext/instance-access".as_ptr(),
            data: (loan.as_ref()).map_or(std::ptr::null_mut(), |l| l.address().handle),
        },
        LV2Feature {
            uri: c"http://lv2plug.in/ns/ext/data-access".as_ptr(),
            data: &mut feat.data_access as *mut LV2_Extension_Data_Feature as *mut c_void,
        },
    ];
    // Not offered, rather than offered as nothing, to a UI it is not lent to.
    let offered = feat.features.len() - if loan.is_some() { 0 } else { 2 };
    for (i, f) in feat.features[..offered].iter().enumerate() {
        feat.ptrs[i] = f as *const LV2Feature;
    }

    // LV2 bundle paths end with '/' by spec.
    let mut bundle = info.bundle.to_string_lossy().into_owned();
    if !bundle.ends_with('/') {
        bundle.push('/');
    }
    let plugin_uri_c = CString::new(plugin_uri).map_err(|_| "NUL in plugin uri")?;
    let bundle_c = CString::new(bundle).map_err(|_| "NUL in bundle path")?;

    let mut widget: LV2UI_Widget = std::ptr::null_mut();
    // Before the UI exists: it may ask the plugin for something while it is
    // being built, and the answer must not find nobody listening.
    link.open();
    // SAFETY: descriptor from the UI library; every pointer we pass lives in
    // `feat`/`ctl`, both boxed into the returned handle.
    let handle = ((*desc).instantiate)(
        desc,
        plugin_uri_c.as_ptr(),
        bundle_c.as_ptr(),
        write_fn,
        ctl_ptr,
        &mut widget,
        feat.ptrs.as_ptr(),
    );
    if handle.is_null() {
        link.close();
        return Err(format!(
            "{} refused to instantiate (likely a required feature we don't provide)",
            info.ui_uri
        ));
    }

    // One without it runs itself, on a thread of its own: an old JUCE does.
    let idle = (*desc).extension_data.and_then(|ed| {
        let p = ed(c"http://lv2plug.in/ns/extensions/ui#idleInterface".as_ptr());
        (!p.is_null()).then_some(p as *const LV2UI_Idle_Interface)
    });

    let mut ui = Lv2UiHandle {
        desc,
        handle,
        idle,
        ctl,
        _features: feat,
        loan: loan.map(|l| Box::new(l) as Box<dyn Any>),
        scratch: Vec::new(),
        closed: false,
    };
    for &(port, value) in initial {
        ui.push_param(port, value);
    }
    let size = ui.take_requested_resize();
    Ok((ui, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::ending::{tests::settle, Home};
    use crate::lv2_lent::{Address, Running};
    use crate::lv2_link::{link, offer, DspEnd, Ports};

    /// An editor written in Rust, behind the same C functions a real one has.
    /// What it was told, and how to reach its host.
    struct Fake {
        told: Vec<(u32, f32)>,
        atoms: Vec<(u32, Vec<u8>)>,
        write: LV2UI_Write_Function,
        controller: LV2UI_Controller,
        /// What it was offered, by the end of the name.
        offered: Vec<String>,
        /// The running plugin, if it was lent it.
        plugin: *const Lent,
    }

    /// A plugin, as far as the fake editor reads one.
    struct Lent {
        log: Arc<Mutex<Vec<&'static str>>>,
    }

    impl Remains for Box<Lent> {
        fn alone(&mut self) -> bool {
            true
        }
    }

    impl Drop for Lent {
        fn drop(&mut self) {
            self.log.lock().unwrap().push("plugin gone");
        }
    }

    unsafe extern "C" fn lent_extension(_: *const c_char) -> *const c_void {
        std::ptr::null()
    }

    const HELLO: [u32; 3] = [4, 99, 1];
    const BYE: [u32; 3] = [4, 99, 0];
    /// A knob whose toolkit reports every change as a turn, ours included.
    const ECHOES: u32 = 3;

    impl Fake {
        unsafe fn say(&self, atom: &[u32; 3]) {
            let transfer = lv2_host::urid(c"http://lv2plug.in/ns/ext/atom#eventTransfer");
            (self.write)(self.controller, 0, 12, transfer, atom.as_ptr().cast());
        }
        unsafe fn turn(&self, port: u32, value: f32) {
            (self.write)(self.controller, port, 4, 0, (&value as *const f32).cast());
        }
    }

    unsafe extern "C" fn fake_new(
        _: *const LV2UI_Descriptor,
        _: *const c_char,
        _: *const c_char,
        write: LV2UI_Write_Function,
        controller: LV2UI_Controller,
        _: *mut LV2UI_Widget,
        mut features: *const *const LV2Feature,
    ) -> LV2UI_Handle {
        let mut fake = Fake {
            told: Vec::new(),
            atoms: Vec::new(),
            write,
            controller,
            offered: Vec::new(),
            plugin: std::ptr::null(),
        };
        while !(*features).is_null() {
            let feature = &**features;
            let uri = CStr::from_ptr(feature.uri).to_str().unwrap();
            fake.offered.push(uri.rsplit('/').next().unwrap().into());
            match uri {
                INSTANCE_ACCESS => fake.plugin = feature.data.cast(),
                DATA_ACCESS => {
                    let access = &*(feature.data as *const LV2_Extension_Data_Feature);
                    assert!(access.data_access.unwrap()(uri.as_ptr().cast()).is_null());
                }
                _ => {}
            }
            features = features.add(1);
        }
        fake.say(&HELLO);
        Box::into_raw(Box::new(fake)).cast()
    }
    unsafe extern "C" fn fake_cleanup(ui: LV2UI_Handle) {
        let fake = Box::from_raw(ui as *mut Fake);
        fake.say(&BYE);
        if let Some(plugin) = fake.plugin.as_ref() {
            plugin.log.lock().unwrap().push("editor gone");
        }
    }
    unsafe extern "C" fn fake_event(
        ui: LV2UI_Handle,
        port: u32,
        size: u32,
        format: u32,
        data: *const c_void,
    ) {
        let fake = &mut *(ui as *mut Fake);
        if format != 0 {
            let atom = std::slice::from_raw_parts(data as *const u8, size as usize);
            fake.atoms.push((port, atom.to_vec()));
            return;
        }
        let value = *(data as *const f32);
        fake.told.push((port, value));
        if port == ECHOES {
            fake.turn(port, value);
        }
    }
    unsafe extern "C" fn fake_idle(_: LV2UI_Handle) -> i32 {
        0
    }
    unsafe extern "C" fn fake_extension(_: *const c_char) -> *const c_void {
        static IDLE: LV2UI_Idle_Interface = LV2UI_Idle_Interface { idle: fake_idle };
        (&IDLE as *const LV2UI_Idle_Interface).cast()
    }

    /// A plugin with a knob at 2 and at 3, a meter at 6, an atom port each way,
    /// and the fake editor open on it.
    fn open() -> (DspEnd, Lv2UiHandle) {
        open_lent(None::<Loan<Box<Lent>>>)
    }

    fn open_lent<T: Remains + 'static>(loan: Option<Loan<T>>) -> (DspEnd, Lv2UiHandle) {
        let (dsp, ui) = link(
            Ports {
                controls: &[2, ECHOES, 6],
                atom_out: 4096,
                atom_in: &[(0, 1024)],
            },
            48_000.0,
        );
        let desc: &'static LV2UI_Descriptor = Box::leak(Box::new(LV2UI_Descriptor {
            uri: c"urn:applause:fake".as_ptr(),
            instantiate: fake_new,
            cleanup: fake_cleanup,
            port_event: Some(fake_event),
            extension_data: Some(fake_extension),
        }));
        let info = UiInfo {
            ui_uri: "urn:applause:fake".into(),
            binary: PathBuf::new(),
            bundle: PathBuf::new(),
            wants_plugin: loan.is_some(),
        };
        let initial = [(2, 0.25), (ECHOES, 0.5)];
        // SAFETY: every function above keeps its side of the C API.
        let (handle, _) = unsafe {
            instantiate(
                desc,
                &info,
                "urn:fake",
                0,
                &initial,
                HashMap::new(),
                &ui,
                loan,
            )
        }
        .expect("the fake opens");
        (dsp, handle)
    }

    fn fake(ui: &mut Lv2UiHandle) -> &mut Fake {
        // SAFETY: `fake_new` made it, and one thread uses it.
        unsafe { &mut *(ui.handle as *mut Fake) }
    }

    /// What the plugin finds on its control input this block.
    fn received(dsp: &mut DspEnd) -> Vec<u8> {
        let mut seq = vec![0u8; 2048];
        seq[0] = 8; // an empty sequence: just its own body header
        dsp.receive(|_, atom| offer(&mut seq, 1024, atom));
        let used = u32::from_ne_bytes(seq[..4].try_into().unwrap()) as usize;
        seq[16..8 + used].to_vec()
    }

    /// A plugin on the engine's side, and what happened to it.
    fn running() -> (Running<Box<Lent>>, Arc<Mutex<Vec<&'static str>>>) {
        let log = Arc::default();
        let plugin = Box::new(Lent {
            log: Arc::clone(&log),
        });
        let address = Address {
            handle: (&raw const *plugin).cast_mut().cast(),
            extension_data: Some(lent_extension),
        };
        // Another of the same, or it would wait for one to take its place.
        Home::new("/a/lent/plugin");
        (
            Running::new(plugin, address, Home::new("/a/lent/plugin")),
            log,
        )
    }

    /// Whoever goes first, the editor is gone before the plugin it points at.
    #[test]
    fn an_editor_that_reads_its_plugin_never_outlives_it() {
        // The way a session does it.
        let (plugin, log) = running();
        let (_dsp, mut ui) = open_lent(plugin.desk().lend());
        assert!(!fake(&mut ui).plugin.is_null());
        ui.close();
        drop(plugin);
        settle();
        assert_eq!(*log.lock().unwrap(), ["editor gone", "plugin gone"]);

        // The engine lets go of it first, and the editor goes on being pumped.
        let (plugin, log) = running();
        let (_dsp, mut ui) = open_lent(plugin.desk().lend());
        std::thread::spawn(move || drop(plugin)).join().unwrap();
        ui.idle();
        settle();
        assert!(log.lock().unwrap().is_empty(), "there is an editor on it");
        ui.close();
        settle();
        assert_eq!(*log.lock().unwrap(), ["editor gone", "plugin gone"]);

        // Nobody closes it at all: it is dropped with the rest of the handle.
        let (plugin, log) = running();
        let (_dsp, ui) = open_lent(plugin.desk().lend());
        drop(plugin);
        drop(ui);
        settle();
        assert_eq!(*log.lock().unwrap(), ["editor gone", "plugin gone"]);

        // Closed and opened again, on the same plugin.
        let (plugin, log) = running();
        for _ in 0..2 {
            let loan = plugin.desk().lend().expect("the last one gave it back");
            drop(open_lent(Some(loan)));
        }
        drop(plugin);
        let want = ["editor gone", "editor gone", "plugin gone"];
        settle();
        assert_eq!(*log.lock().unwrap(), want);
    }

    #[test]
    fn only_an_editor_that_is_lent_its_plugin_is_offered_it() {
        let (_dsp, mut ui) = open();
        let offered = |ui: &mut Lv2UiHandle, what: &str| {
            let offered = &fake(ui).offered;
            assert!(offered.iter().any(|o| o == "urid#map"), "{offered:?}");
            offered.iter().any(|o| o == what)
        };
        assert!(!offered(&mut ui, "instance-access"));
        assert!(!offered(&mut ui, "data-access"));
        let (plugin, _) = running();
        let (_dsp, mut ui) = open_lent(plugin.desk().lend());
        assert!(offered(&mut ui, "instance-access"));
        assert!(offered(&mut ui, "data-access"));
    }

    #[test]
    fn a_binary_with_a_function_missing_is_an_error_and_not_the_end_of_the_program() {
        // As the Stereo Balance Control's editor is here: it wants FreeType and
        // does not say so. The compiler is the one Rust links with.
        let dir = tempfile::tempdir().unwrap();
        let (c, so) = (dir.path().join("ui.c"), dir.path().join("ui.so"));
        std::fs::write(&c, "void nowhere(void); void open(void) { nowhere(); }").unwrap();
        let built = std::process::Command::new("cc")
            .args(["-shared", "-fPIC", "-o"])
            .args([&so, &c])
            .status();
        if !built.is_ok_and(|s| s.success()) {
            eprintln!("no C compiler — skipping");
            return;
        }
        let why = load_lib(&so).map(|_| ()).unwrap_err();
        assert!(why.contains("nowhere"), "it names what is missing: {why}");
    }

    #[test]
    fn a_meter_moves_in_an_open_editor() {
        let (dsp, mut ui) = open();
        fake(&mut ui).told.clear();
        let meter = dsp.slot(6).unwrap();
        for v in [-20.0, -10.0, -3.0] {
            dsp.publish(meter, v);
        }
        assert!(!ui.idle());
        assert_eq!(fake(&mut ui).told, vec![(6, -3.0)], "the latest, once");

        ui.idle();
        assert_eq!(fake(&mut ui).told.len(), 1, "a still meter is not news");
        assert!(ui.take_writes().is_empty());
    }

    #[test]
    fn an_atom_crosses_both_ways() {
        let (mut dsp, mut ui) = open();
        // Said from inside `instantiate`, which is where most say it.
        let hello: Vec<u8> = HELLO.iter().flat_map(|w| w.to_ne_bytes()).collect();
        assert_eq!(received(&mut dsp)[8..20], hello);
        assert!(received(&mut dsp).is_empty());

        let sequence = lv2_host::urid(c"http://lv2plug.in/ns/ext/atom#Sequence");
        let mut seq = Vec::new();
        for w in [8 + 8 + 16, sequence, 0, 0, /* frame */ 0, 0] {
            seq.extend(w.to_ne_bytes());
        }
        seq.extend(&hello);
        seq.resize(64, 0);
        dsp.send(1, &seq, sequence);
        ui.idle();
        assert_eq!(fake(&mut ui).atoms, vec![(1, hello)]);

        // Its last word arrives, and then nobody is listening.
        ui.close();
        let bye: Vec<u8> = BYE.iter().flat_map(|w| w.to_ne_bytes()).collect();
        assert_eq!(received(&mut dsp)[8..20], bye);
        assert!(!dsp.open());
    }

    #[test]
    fn a_knob_follows_automation_and_an_echo_of_it_is_not_a_turn() {
        let (dsp, mut ui) = open();
        assert_eq!(fake(&mut ui).told, vec![(2, 0.25), (ECHOES, 0.5)]);
        // The plugin reports where the knobs were put: already showing.
        for (port, v) in [(2, 0.25), (ECHOES, 0.5)] {
            dsp.publish(dsp.slot(port).unwrap(), v);
        }
        // Just after the host placed them, so held back — and then dropped,
        // there being nothing new in it.
        ui.idle();
        std::thread::sleep(std::time::Duration::from_millis(320));
        ui.idle();
        assert_eq!(fake(&mut ui).told.len(), 2);
        // Nearly every frame of an open editor has nothing new in it.
        let (_, report) = applause_rt::alloc::count_allocs(|| ui.idle());
        assert_eq!(report.count, 0, "{report}");

        // A lane moves both.
        for port in [2, ECHOES] {
            dsp.publish(dsp.slot(port).unwrap(), 0.75);
        }
        ui.idle();
        assert_eq!(fake(&mut ui).told[2..], [(2, 0.75), (ECHOES, 0.75)]);
        assert!(ui.take_writes().is_empty(), "the echo is not an edit");
    }

    #[test]
    fn a_knob_turned_in_the_editor_is_an_edit_and_is_not_turned_back() {
        let (dsp, mut ui) = open();
        let seen = fake(&mut ui).told.len();
        unsafe {
            fake(&mut ui).turn(2, 0.3);
            fake(&mut ui).turn(2, 0.4);
        }
        assert_eq!(ui.take_writes(), vec![(2, 0.3), (2, 0.4)]);
        // The document sends the first one back, then the engine does.
        dsp.publish(dsp.slot(2).unwrap(), 0.3);
        ui.idle();
        ui.push_param(2, 0.4);
        assert_eq!(fake(&mut ui).told.len(), seen);
        // An undo is somebody else's move, and is shown at once.
        ui.push_param(2, 0.25);
        assert_eq!(fake(&mut ui).told[seen..], [(2, 0.25)]);
    }

    #[test]
    fn a_resize_and_a_port_symbol_reach_the_controller() {
        let (_dsp, ui) = link(
            Ports {
                controls: &[],
                atom_out: 0,
                atom_in: &[],
            },
            48_000.0,
        );
        let ports = [(c"cutoff".to_owned(), 7u32)].into_iter().collect();
        let ctl = Box::new(UiController::new(ports, ui));
        let p = &*ctl as *const UiController as *mut c_void;
        unsafe {
            assert_eq!(resize_fn(p, 640, 480), 0);
            assert_eq!(port_index_fn(p, c"cutoff".as_ptr()), 7);
            assert_eq!(port_index_fn(p, c"nope".as_ptr()), LV2UI_INVALID_PORT_INDEX);
        }
        assert_eq!(*ctl.resize.lock().unwrap(), Some((640, 480)));
    }

    /// One registry for the editor and the instance, and it answers both ways.
    #[test]
    fn an_editor_maps_uris_to_the_numbers_the_plugin_was_given() {
        unsafe {
            let a = urid_map_fn(std::ptr::null_mut(), c"urn:applause:test-a".as_ptr());
            let b = urid_map_fn(std::ptr::null_mut(), c"urn:applause:test-b".as_ptr());
            assert_ne!(a, 0);
            assert_ne!(a, b);
            assert_eq!(
                a,
                urid_map_fn(std::ptr::null_mut(), c"urn:applause:test-a".as_ptr())
            );
            let back = urid_unmap_fn(std::ptr::null_mut(), a);
            assert_eq!(
                CStr::from_ptr(back).to_str().unwrap(),
                "urn:applause:test-a"
            );
            assert_eq!(a, lv2_host::urid(c"urn:applause:test-a"));
        }
    }

    /// Discovery answers for scanned plugins without touching X11 (UIs are
    /// only instantiated against a live parent window).
    #[test]
    fn discovers_x11_uis_for_installed_plugins() {
        let _alone = crate::real_plugins::alone();
        let found = crate::lv2_host::scan_lv2();
        if found.is_empty() {
            eprintln!("no LV2 plugins installed — skipping");
            return;
        }
        let mut with_ui = 0;
        for d in &found {
            let crate::PluginKey::Lv2 { uri } = &d.key else {
                continue;
            };
            if let Some(info) = x11_ui_for(uri) {
                assert!(
                    info.binary.exists(),
                    "{}: binary {:?} missing",
                    uri,
                    info.binary
                );
                assert!(
                    info.bundle.exists(),
                    "{}: bundle {:?} missing",
                    uri,
                    info.bundle
                );
                assert!(info.ui_uri.starts_with("http") || info.ui_uri.contains(':'));
                with_ui += 1;
            }
        }
        eprintln!(
            "{with_ui} of {} LV2 plugins advertise an X11 UI",
            found.len()
        );
    }
}
