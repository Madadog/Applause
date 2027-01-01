//! VST3 hosting on the raw COM ABI (via the `vst3` crate's bindings).
//!
//! Unlike CLAP (clack) and LV2 (livi), no Rust hosting layer exists for VST3,
//! so this module *is* the host: it loads `.vst3` bundles, walks their class
//! factories, wires the component/controller pair, and implements the host-side
//! COM objects a plugin calls back into (event lists, parameter queues, state
//! streams, a host-application context). The engine-facing result is the same
//! [`Plugin`] the mixer already runs — it never knows the format.
//!
//! Threading follows the CLAP pattern: everything up to activation happens on
//! the calling (main) thread; the [`Vst3Plugin`] processor then crosses to the
//! audio thread. COM refcounts are atomic, so the [`Vst3Handle`] parked on the
//! main thread can keep component/controller refs for save-time state capture
//! (`getState` from the UI thread while processing runs is the API's intended
//! model). An instance is terminated and released as [`crate::ending`] says; a
//! module, once loaded, stays.
//!
//! Scope: audio processing, MIDI notes (+CC/bend via `IMidiMapping`),
//! normalized parameters, component+controller state persistence, latency,
//! parameters and messages from the processor to the controller (see
//! [`Vst3Handle::catch_up`] — it is what a meter in the editor draws),
//! and the plugin's own GUI — `IPlugView` embedded into a host-provided X11
//! window, with the Linux `IRunLoop` (fd + timer pumping) JUCE-style plugins
//! require. GUI param edits arrive via `IComponentHandler::performEdit` and
//! are drained by the session into its regular param path.

// The COM trait impls keep the VST3 SDK's camelCase parameter names.
#![allow(non_snake_case)]

use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use vst3::Steinberg::Linux::{
    IEventHandler, IEventHandlerTrait, IRunLoop, IRunLoopTrait, ITimerHandler, ITimerHandlerTrait,
};
use vst3::Steinberg::Vst::{
    AudioBusBuffers, BusDirections_, BusInfo, Event, Event_::EventTypes_, IAudioProcessor,
    IAudioProcessorTrait, IComponent, IComponentHandler, IComponentHandlerTrait, IComponentTrait,
    IConnectionPoint, IEditController, IEditControllerTrait, IEventList, IEventListTrait,
    IHostApplication, IHostApplicationTrait, IMidiMapping, IMidiMappingTrait, IParamValueQueue,
    IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait, MediaTypes_, NoteOffEvent,
    NoteExpressionValueEvent, NoteOnEvent, PolyPressureEvent, ParamID, ParamValue, ParameterInfo, ParameterInfo_::ParameterFlags_,
    ProcessContext, ProcessData, ProcessModes_, ProcessSetup, RestartFlags_, SpeakerArr,
    SpeakerArrangement, String128, SymbolicSampleSizes_,
};
use vst3::Steinberg::{
    char16, int32, int64, kPlatformTypeX11EmbedWindowID, kResultOk, kResultTrue, tresult, FUnknown,
    IBStream, IBStreamTrait, IBStream_::IStreamSeekMode_, IPlugFrame, IPlugFrameTrait, IPlugView,
    IPlugViewContentScaleSupport, IPlugViewContentScaleSupportTrait, IPlugViewTrait,
    IPluginBaseTrait, IPluginFactory, IPluginFactory2, IPluginFactory2Trait, IPluginFactoryTrait,
    PClassInfo, PClassInfo2, PFactoryInfo, ViewRect, TUID,
};
use vst3::{Class, ComPtr, ComRef, ComWrapper, Interface};

use crate::ending::{Half, Home};
use crate::held::Held;
use crate::mirror::{Levels, Shown};
use crate::song::{vst3_context, Told};
use crate::vst3_end::{Offer, Vst3Remains};
use crate::vst3_notes::Numbered;
use crate::vst3_link::{self, HostAttributes, HostMessage, Post};
use crate::{Instantiated, PluginDesc, PluginHandle, PluginKey};
use applause_plugin::{NoteEvent, NoteExpr, Out, Outs, ParamInfo, CHANNELS, Plugin, PluginKind, SongPosition};

/// Room for parameter changes between two process calls beyond one for each
/// parameter there is: a wheel or a lane is several in a block.
const PARAM_PENDING_CAPACITY: usize = 256;
/// How many parameters are told their value in one block. The rest are told in
/// the next.
const PARAM_IN_MOST: usize = 4096;
/// Queues for the plugin's own changes in a block. It has to hold every meter of
/// a many-banded plugin, and one refused is one that stands still.
const PARAM_OUT_POOL: usize = 256;
/// Points kept per queue. A queue that is full keeps the latest.
const PARAM_POINTS: usize = 8;
/// Note/CC events per block cap (input list is cleared each block).
const EVENT_CAPACITY: usize = 512;
/// What one channel has: its controllers, aftertouch (128) and the wheel (129).
const CONTROLLERS: usize = 130;

// ---------------------------------------------------------------------------
// small string / uid helpers
// ---------------------------------------------------------------------------

fn char8_to_string(b: &[c_char]) -> String {
    let bytes: Vec<u8> = b
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn utf16_to_string(b: &[char16]) -> String {
    let units: Vec<u16> = b.iter().take_while(|&&c| c != 0).copied().collect();
    String::from_utf16_lossy(&units)
}

/// A class UID as our stable save-file key: 32 lowercase hex chars of the TUID
/// bytes in memory order (Linux VST3 has no COM byte-swizzling to worry about).
fn tuid_to_hex(t: &TUID) -> String {
    t.iter().map(|b| format!("{:02x}", *b as u8)).collect()
}

fn hex_to_tuid(s: &str) -> Option<TUID> {
    if s.len() != 32 {
        return None;
    }
    let mut t: TUID = [0; 16];
    for (i, byte) in t.iter_mut().enumerate() {
        *byte = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()? as c_char;
    }
    Some(t)
}

// ---------------------------------------------------------------------------
// module loading + discovery
// ---------------------------------------------------------------------------

struct Vst3Module {
    factory: ComPtr<IPluginFactory>,
}

/// dlopen'd modules, kept for the life of the process (a re-scan or a second
/// instance reuses the entry; nothing is ever dlclosed — plugins with global
/// state don't survive unload/reload anyway).
fn module_cache() -> &'static Mutex<HashMap<PathBuf, &'static Vst3Module>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, &'static Vst3Module>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The platform dir inside a bundle: `<name>.vst3/Contents/<arch>-linux/`.
fn platform_dir() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "aarch64-linux",
        _ => "x86_64-linux",
    }
}

/// Resolve a `.vst3` path (bundle dir or bare file) to the shared object to
/// dlopen.
fn resolve_so(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    let dir = path.join("Contents").join(platform_dir());
    let preferred = path
        .file_stem()
        .map(|stem| dir.join(format!("{}.so", stem.to_string_lossy())))
        .filter(|p| p.is_file());
    if preferred.is_some() {
        return preferred;
    }
    // Bundle whose .so is named differently: take the first shared object.
    let mut sos: Vec<PathBuf> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "so").unwrap_or(false))
        .collect();
    sos.sort();
    sos.into_iter().next()
}

/// Load (or fetch the cached) module at `path` and return its factory.
fn load_module(path: &Path) -> Result<&'static Vst3Module, String> {
    let key = path.to_path_buf();
    let mut cache = module_cache().lock().unwrap();
    if let Some(m) = cache.get(&key) {
        return Ok(m);
    }
    let so = resolve_so(path).ok_or_else(|| format!("no shared object inside {path:?}"))?;

    // SAFETY: loading and running third-party native code; trusted install dirs.
    // The library handle is intentionally leaked (never dlclosed) — see the
    // module docs for the teardown model.
    unsafe {
        let lib =
            libloading::os::unix::Library::new(&so).map_err(|e| format!("dlopen {so:?}: {e}"))?;
        let raw = lib.into_raw();
        let lib = std::mem::ManuallyDrop::new(libloading::os::unix::Library::from_raw(raw));

        // Linux VST3 modules export ModuleEntry/ModuleExit around the factory.
        if let Ok(entry) = lib.get::<unsafe extern "C" fn(*mut c_void) -> bool>(b"ModuleEntry\0") {
            if !entry(raw) {
                return Err(format!("{so:?}: ModuleEntry refused"));
            }
        }
        let get_factory = lib
            .get::<unsafe extern "C" fn() -> *mut IPluginFactory>(b"GetPluginFactory\0")
            .map_err(|e| format!("{so:?}: no GetPluginFactory: {e}"))?;
        let factory = ComPtr::from_raw(get_factory())
            .ok_or_else(|| format!("{so:?}: GetPluginFactory returned null"))?;

        let module: &'static Vst3Module = Box::leak(Box::new(Vst3Module { factory }));
        cache.insert(key, module);
        Ok(module)
    }
}

/// One discovered audio class inside a module.
struct ClassEntry {
    cid: TUID,
    name: String,
    vendor: String,
    kind: PluginKind,
}

fn classes_of(module: &Vst3Module) -> Vec<ClassEntry> {
    let factory = &module.factory;
    let f2 = factory.cast::<IPluginFactory2>();
    let mut factory_vendor = String::new();
    unsafe {
        let mut finfo: PFactoryInfo = std::mem::zeroed();
        if factory.getFactoryInfo(&mut finfo) == kResultOk {
            factory_vendor = char8_to_string(&finfo.vendor);
        }
    }
    let mut out = Vec::new();
    let n = unsafe { factory.countClasses() };
    for i in 0..n {
        unsafe {
            let mut info: PClassInfo = std::mem::zeroed();
            if factory.getClassInfo(i, &mut info) != kResultOk {
                continue;
            }
            if char8_to_string(&info.category) != "Audio Module Class" {
                continue;
            }
            let mut name = char8_to_string(&info.name);
            let mut vendor = factory_vendor.clone();
            let mut kind = PluginKind::Effect;
            if let Some(f2) = &f2 {
                let mut info2: PClassInfo2 = std::mem::zeroed();
                if f2.getClassInfo2(i, &mut info2) == kResultOk {
                    name = char8_to_string(&info2.name);
                    let v = char8_to_string(&info2.vendor);
                    if !v.is_empty() {
                        vendor = v;
                    }
                    if char8_to_string(&info2.subCategories).contains("Instrument") {
                        kind = PluginKind::Instrument;
                    }
                }
            }
            out.push(ClassEntry {
                cid: info.cid,
                name,
                vendor,
                kind,
            });
        }
    }
    out
}

fn vst3_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        roots.push(PathBuf::from(home).join(".vst3"));
    }
    roots.push(PathBuf::from("/usr/lib/vst3"));
    roots.push(PathBuf::from("/usr/lib64/vst3"));
    roots.push(PathBuf::from("/usr/local/lib/vst3"));
    roots
}

/// Every `.vst3` bundle under the standard install roots, **without loading
/// any of them**.
///
/// `read_dir` and nothing else — no `dlopen`, no module init, nothing a third
/// party can crash. `applause-scan` enumerates here (safely, in the DAW's own
/// process) and does the loading one bundle at a time in a child.
///
/// There is deliberately no denylist of bundles too dangerous to load: a
/// plugin that crashes *after* it has been scanned costs nothing (its findings
/// are already home, and the cache means it is never loaded again), and one
/// that crashes on the way *in* is quarantined by name at the moment it does
/// it. A list that has to be edited, rebuilt and shipped is the wrong shape for
/// a fact about somebody else's machine.
pub fn vst3_bundles() -> Vec<PathBuf> {
    let mut bundles = Vec::new();
    for root in vst3_roots() {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if !p
                .extension()
                .map(|x| x.eq_ignore_ascii_case("vst3"))
                .unwrap_or(false)
            {
                continue;
            }
            bundles.push(p);
        }
    }
    bundles.sort();
    bundles.dedup();
    bundles
}

/// Every VST3 audio class under the standard install roots. `dlopen`s each
/// bundle (running its init code), so callers should do it lazily, off the
/// renderer's startup path. A module that panics the scan is skipped.
pub fn scan_vst3() -> Vec<PluginDesc> {
    let bundles = vst3_bundles();

    let mut out = Vec::new();
    for b in &bundles {
        let found = std::panic::catch_unwind(|| match load_module(b) {
            Ok(m) => classes_of(m)
                .into_iter()
                .map(|c| PluginDesc {
                    key: PluginKey::Vst3 {
                        module: b.clone(),
                        uid: tuid_to_hex(&c.cid),
                    },
                    name: c.name,
                    vendor: c.vendor,
                    kind: c.kind,
                })
                .collect(),
            Err(e) => {
                eprintln!("vst3 scan: {e}");
                Vec::new()
            }
        })
        .unwrap_or_default();
        out.extend(found);
    }
    out
}

/// Load **one** bundle and list its audio classes (same desc shape as
/// [`scan_vst3`]).
///
/// The unit `applause-scan` runs in a child process, and the `vst3probe`
/// example's single-bundle mode. A module that kills the process here kills a
/// child that was scanning exactly one known bundle, which is what turns a
/// crash into a diagnosis.
pub fn scan_vst3_bundle(path: &Path) -> Vec<PluginDesc> {
    match load_module(path) {
        Ok(m) => classes_of(m)
            .into_iter()
            .map(|c| PluginDesc {
                key: PluginKey::Vst3 {
                    module: path.to_path_buf(),
                    uid: tuid_to_hex(&c.cid),
                },
                name: c.name,
                vendor: c.vendor,
                kind: c.kind,
            })
            .collect(),
        Err(e) => {
            eprintln!("vst3 probe: {e}");
            Vec::new()
        }
    }
}

// ---------------------------------------------------------------------------
// host-side COM objects
// ---------------------------------------------------------------------------

fn write_string128(s: &str, out: *mut String128) {
    unsafe {
        let dst = &mut *out;
        for d in dst.iter_mut() {
            *d = 0;
        }
        for (i, u) in s.encode_utf16().take(127).enumerate() {
            dst[i] = u as char16;
        }
    }
}

/// The host context handed to `IPluginBase::initialize`.
struct HostApp;

impl Class for HostApp {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        write_string128("Applause", name);
        kResultOk
    }
    unsafe fn createInstance(
        &self,
        cid: *mut TUID,
        _iid: *mut TUID,
        obj: *mut *mut c_void,
    ) -> tresult {
        if cid.is_null() || obj.is_null() {
            return vst3::Steinberg::kInvalidArgument;
        }
        let guid = tuid_guid(&*cid);
        if guid == vst3::Steinberg::Vst::IMessage::IID {
            let msg = ComWrapper::new(HostMessage::new());
            let ptr = msg.to_com_ptr::<vst3::Steinberg::Vst::IMessage>().unwrap();
            *obj = ptr.into_raw() as *mut c_void;
            return kResultOk;
        }
        if guid == vst3::Steinberg::Vst::IAttributeList::IID {
            let attrs = ComWrapper::new(HostAttributes::default());
            let ptr = attrs
                .to_com_ptr::<vst3::Steinberg::Vst::IAttributeList>()
                .unwrap();
            *obj = ptr.into_raw() as *mut c_void;
            return kResultOk;
        }
        vst3::Steinberg::kNoInterface
    }
}

fn tuid_guid(t: &TUID) -> vst3::com_scrape_types::Guid {
    t.map(|c| c as u8)
}

/// The global host context object, alive for the process (components keep the
/// pointer).
fn host_context() -> ComPtr<IHostApplication> {
    static HOST: OnceLock<ComWrapper<HostApp>> = OnceLock::new();
    HOST.get_or_init(|| ComWrapper::new(HostApp))
        .to_com_ptr::<IHostApplication>()
        .unwrap()
}

/// Cap on GUI-originated edits buffered between pumps (a stuck pump must not
/// let a knob-waggling user grow this unbounded).
const GUI_EDIT_CAPACITY: usize = 1024;

/// State shared between the per-instance host COM objects (component handler,
/// plug frame / run loop) and the parked [`Vst3Handle`]. Everything is
/// main-thread traffic in practice, but plugins may technically call
/// `performEdit` from anywhere, hence the mutexes.
#[derive(Default)]
struct GuiShared {
    /// What the controller has been told each parameter is, and which of them
    /// are being turned in the editor right now.
    shown: Mutex<Shown>,
    /// The parameter the controller is being told about this instant, plus
    /// one; 0 is none.
    telling: AtomicU64,
    /// `performEdit` stream from the plugin's own GUI: (param id, normalized
    /// value). The session drains this each frame and routes it through the
    /// same param path as inspector drags — that's what actually delivers the
    /// edit to the audio-thread processor (unlike CLAP, a VST3 controller and
    /// processor are separate objects; the host must ferry edits between them).
    edits: Mutex<Vec<(u32, f64)>>,
    /// Latest `IPlugFrame::resizeView` request (physical pixels), not yet
    /// applied to the host window.
    resize: Mutex<Option<(u32, u32)>>,
    /// The plugin says its values changed wholesale, or its latency: see
    /// [`crate::GuiTick`].
    stale: AtomicBool,
    late: AtomicBool,
    /// `IRunLoop` fd registrations: (handler, fd). Polled each pump.
    fds: Mutex<Vec<(ComPtr<IEventHandler>, i32)>>,
    /// `IRunLoop` timer registrations. Fired each pump when due.
    timers: Mutex<Vec<TimerEntry>>,
}

impl GuiShared {
    /// Bring the controller up to date with the processor.
    ///
    /// The two are separate objects and the host is all that joins them. What
    /// the processor writes to its `outputParameterChanges` is how the standard
    /// has a meter move, and what the host itself sends the processor (an
    /// automation lane) is news to the controller too. Many plugins share
    /// memory between the two and need neither; the rest stand still without.
    /// Called while a view is open and as one opens; until then [`Levels`]
    /// keeps the latest.
    fn catch_up(&self, controller: &ComPtr<IEditController>, levels: &Levels, now: Instant) {
        let mut news = Vec::new();
        {
            let mut shown = self.shown.lock().unwrap();
            levels.take(|id, value| {
                if shown.heard(id, value, now) {
                    news.push((id, value));
                }
            });
            shown.settle(now, |id, value| news.push((id, value)));
        }
        // With the lock released: the controller may call `performEdit`.
        for (id, value) in news {
            self.tell(controller, id, value);
        }
    }

    fn tell(&self, controller: &ComPtr<IEditController>, id: u32, value: f64) {
        self.telling.store(id as u64 + 1, Ordering::Relaxed);
        // SAFETY: a live controller, on the main thread.
        unsafe {
            let _ = controller.setParamNormalized(id, value.clamp(0.0, 1.0));
        }
        self.telling.store(0, Ordering::Relaxed);
    }
}

struct TimerEntry {
    handler: ComPtr<ITimerHandler>,
    period: Duration,
    next: Instant,
}

/// Per-instance `IComponentHandler`: records the GUI's `performEdit` stream
/// into [`GuiShared`] (drained by the session each frame); edit-gesture
/// brackets are acknowledged and dropped. Of a restart it takes note that values
/// or the latency have changed, for the next tick; the component is not made to
/// start again, which would silence it for as long as that takes.
struct Handler {
    shared: Arc<GuiShared>,
}

impl Class for Handler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        // A controller that answers being told a value by reporting an edit of
        // it: nobody turned anything, and during an automation lane it would be
        // an edit in the document every frame.
        if self.shared.telling.load(Ordering::Relaxed) == id as u64 + 1 {
            return kResultOk;
        }
        let moved = (self.shared.shown.lock().unwrap()).moved(id, value, Instant::now());
        if !moved {
            return kResultOk;
        }
        let mut edits = self.shared.edits.lock().unwrap();
        if edits.len() < GUI_EDIT_CAPACITY {
            edits.push((id, value));
        } else if let Some(last) = edits.iter().rposition(|(of, _)| *of == id) {
            // Nobody has read them for a while. It still ends up where it was
            // left.
            edits[last].1 = value;
        } else {
            self.shared.stale.store(true, Ordering::Release);
        }
        kResultOk
    }
    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        // It changed its own values wholesale, a preset say, so what it was
        // last told is no guide to what it shows.
        if flags as u32 & RestartFlags_::kParamValuesChanged as u32 != 0 {
            *self.shared.shown.lock().unwrap() = Shown::default();
            self.shared.stale.store(true, Ordering::Release);
        }
        let late = RestartFlags_::kLatencyChanged as u32 | RestartFlags_::kReloadComponent as u32;
        if flags as u32 & late != 0 {
            self.shared.late.store(true, Ordering::Release);
        }
        kResultOk
    }
}

/// The host-side window frame handed to an [`IPlugView`]: takes the plugin's
/// resize requests (`IPlugFrame`) and — queried off this same object via
/// `queryInterface`, as the spec prescribes on Linux — provides the `IRunLoop`
/// that JUCE-style plugins require for their fd/timer event pumping. The
/// session drives both from its per-frame pump.
struct Frame {
    shared: Arc<GuiShared>,
}

impl Class for Frame {
    type Interfaces = (IPlugFrame, IRunLoop);
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, _view: *mut IPlugView, newSize: *mut ViewRect) -> tresult {
        if newSize.is_null() {
            return kResultOk;
        }
        let r = &*newSize;
        let (w, h) = (
            (r.right - r.left).max(1) as u32,
            (r.bottom - r.top).max(1) as u32,
        );
        *self.shared.resize.lock().unwrap() = Some((w, h));
        // The host window resize + the answering `onSize` happen when the
        // session drains `take_requested_resize` (same deferred model as the
        // CLAP host's `request_resize`).
        kResultOk
    }
}

impl IRunLoopTrait for Frame {
    unsafe fn registerEventHandler(
        &self,
        handler: *mut IEventHandler,
        fd: vst3::Steinberg::Linux::FileDescriptor,
    ) -> tresult {
        let Some(h) = ComRef::from_raw(handler).map(|r| r.to_com_ptr()) else {
            return vst3::Steinberg::kInvalidArgument;
        };
        self.shared.fds.lock().unwrap().push((h, fd));
        kResultOk
    }
    unsafe fn unregisterEventHandler(&self, handler: *mut IEventHandler) -> tresult {
        self.shared
            .fds
            .lock()
            .unwrap()
            .retain(|(h, _)| h.as_ptr() != handler);
        kResultOk
    }
    unsafe fn registerTimer(
        &self,
        handler: *mut ITimerHandler,
        milliseconds: vst3::Steinberg::Linux::TimerInterval,
    ) -> tresult {
        let Some(h) = ComRef::from_raw(handler).map(|r| r.to_com_ptr()) else {
            return vst3::Steinberg::kInvalidArgument;
        };
        let period = Duration::from_millis(milliseconds.max(1));
        self.shared.timers.lock().unwrap().push(TimerEntry {
            handler: h,
            period,
            next: Instant::now() + period,
        });
        kResultOk
    }
    unsafe fn unregisterTimer(&self, handler: *mut ITimerHandler) -> tresult {
        self.shared
            .timers
            .lock()
            .unwrap()
            .retain(|t| t.handler.as_ptr() != handler);
        kResultOk
    }
}

/// Input/output event list. The audio thread refills it via the `Mutex` —
/// always uncontended (only the audio thread and the plugin's process call, on
/// the same thread, touch it), so the lock is a cheap atomic.
struct EventList {
    events: Mutex<Vec<Event>>,
}

impl EventList {
    fn new() -> ComWrapper<EventList> {
        ComWrapper::new(EventList {
            events: Mutex::new(Vec::with_capacity(EVENT_CAPACITY)),
        })
    }
}

impl Class for EventList {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for EventList {
    unsafe fn getEventCount(&self) -> int32 {
        self.events.lock().unwrap().len() as int32
    }
    unsafe fn getEvent(&self, index: int32, e: *mut Event) -> tresult {
        match self.events.lock().unwrap().get(index as usize) {
            Some(ev) => {
                *e = *ev;
                kResultOk
            }
            None => vst3::Steinberg::kInvalidArgument,
        }
    }
    unsafe fn addEvent(&self, e: *mut Event) -> tresult {
        let mut evs = self.events.lock().unwrap();
        if evs.len() < EVENT_CAPACITY && !e.is_null() {
            evs.push(*e);
        }
        kResultOk
    }
}

/// One per-parameter change queue (host-owned pool slot).
struct ParamQueue {
    id: Mutex<ParamID>,
    points: Mutex<Vec<(int32, ParamValue)>>,
}

impl Class for ParamQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for ParamQueue {
    unsafe fn getParameterId(&self) -> ParamID {
        *self.id.lock().unwrap()
    }
    unsafe fn getPointCount(&self) -> int32 {
        self.points.lock().unwrap().len() as int32
    }
    unsafe fn getPoint(
        &self,
        index: int32,
        sampleOffset: *mut int32,
        value: *mut ParamValue,
    ) -> tresult {
        match self.points.lock().unwrap().get(index as usize) {
            Some((off, v)) => {
                if !sampleOffset.is_null() {
                    *sampleOffset = *off;
                }
                if !value.is_null() {
                    *value = *v;
                }
                kResultOk
            }
            None => vst3::Steinberg::kInvalidArgument,
        }
    }
    unsafe fn addPoint(
        &self,
        sampleOffset: int32,
        value: ParamValue,
        index: *mut int32,
    ) -> tresult {
        let mut pts = self.points.lock().unwrap();
        // This runs inside `process`, so the list never grows past what it
        // was given.
        if pts.len() < pts.capacity() {
            pts.push((sampleOffset, value));
        } else if let Some(last) = pts.last_mut() {
            *last = (sampleOffset, value);
        }
        if !index.is_null() {
            *index = (pts.len() as int32) - 1;
        }
        kResultOk
    }
}

/// `IParameterChanges` over a fixed pool of [`ParamQueue`]s. Serves both roles:
/// the host fills it for the plugin's input, and hands an empty one to the
/// plugin as the output sink (`addParameterData` allocates from the pool).
struct ParamChanges {
    queues: Vec<ComWrapper<ParamQueue>>,
    used: Mutex<Used>,
}

/// Which queues this block has taken, and for what.
///
/// Hashed, because a plugin asks for a queue by id for every meter in every
/// block, and looking through the ones already taken costs the square of them.
struct Used {
    count: usize,
    /// Twice the pool or more, so a probe is short and always ends. A place
    /// last written in another block is an empty one, which makes starting
    /// over free.
    places: Box<[Place]>,
    block: u32,
}

#[derive(Clone, Copy, Default)]
struct Place {
    block: u32,
    id: ParamID,
    queue: u32,
}

impl Used {
    fn new(pool: usize) -> Self {
        Self {
            count: 0,
            places: vec![Place::default(); (pool * 2).next_power_of_two()].into(),
            block: 1,
        }
    }

    fn clear(&mut self) {
        self.count = 0;
        self.block = self.block.wrapping_add(1);
        if self.block == 0 {
            self.places.fill(Place::default());
            self.block = 1;
        }
    }

    /// The queue holding `id`, taking the next of `pool` for it if it has none.
    /// The flag says it was taken just now. `None` is a pool used up.
    fn claim(&mut self, id: ParamID, pool: usize) -> Option<(usize, bool)> {
        let last = self.places.len() - 1;
        // The high half of the product is the well mixed one.
        let mut at = (id.wrapping_mul(0x9E37_79B1) >> 16) as usize & last;
        loop {
            let place = &mut self.places[at];
            if place.block != self.block {
                if self.count == pool {
                    return None;
                }
                *place = Place {
                    block: self.block,
                    id,
                    queue: self.count as u32,
                };
                self.count += 1;
                return Some((self.count - 1, true));
            }
            if place.id == id {
                return Some((place.queue as usize, false));
            }
            at = (at + 1) & last;
        }
    }
}

impl ParamChanges {
    fn new(pool: usize) -> ComWrapper<ParamChanges> {
        ComWrapper::new(ParamChanges {
            queues: (0..pool)
                .map(|_| {
                    ComWrapper::new(ParamQueue {
                        id: Mutex::new(0),
                        points: Mutex::new(Vec::with_capacity(PARAM_POINTS)),
                    })
                })
                .collect(),
            used: Mutex::new(Used::new(pool)),
        })
    }
}

impl ParamChanges {
    /// Reset and refill from `(id, normalized)` pairs — one queue per distinct
    /// id, one point at frame 0 (block-start delivery, like the CLAP host).
    /// Returns how many there was room for.
    fn fill(&self, changes: &[(u32, f64)]) -> usize {
        let mut used = self.used.lock().unwrap();
        used.clear();
        for (n, &(id, v)) in changes.iter().enumerate() {
            let Some((qi, _)) = self.claim(&mut used, id) else {
                return n;
            };
            let mut pts = self.queues[qi].points.lock().unwrap();
            pts.clear();
            pts.push((0, v));
        }
        changes.len()
    }

    /// [`Used::claim`], with a queue taken just now made ready.
    fn claim(&self, used: &mut Used, id: ParamID) -> Option<(usize, bool)> {
        let (qi, new) = used.claim(id, self.queues.len())?;
        if new {
            *self.queues[qi].id.lock().unwrap() = id;
            self.queues[qi].points.lock().unwrap().clear();
        }
        Some((qi, new))
    }

    fn clear(&self) {
        self.used.lock().unwrap().clear();
    }

    /// Where each parameter written since [`clear`](Self::clear) ended up.
    fn ends(&self, mut each: impl FnMut(u32, f64)) {
        let used = self.used.lock().unwrap().count;
        for q in &self.queues[..used] {
            if let Some((_, value)) = q.points.lock().unwrap().last() {
                each(*q.id.lock().unwrap(), *value);
            }
        }
    }
}

impl Class for ParamChanges {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for ParamChanges {
    unsafe fn getParameterCount(&self) -> int32 {
        self.used.lock().unwrap().count as int32
    }
    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        let used = self.used.lock().unwrap().count;
        if index < 0 || index as usize >= used {
            return std::ptr::null_mut();
        }
        self.queues[index as usize]
            .as_com_ref::<IParamValueQueue>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut())
    }
    unsafe fn addParameterData(
        &self,
        id: *const ParamID,
        index: *mut int32,
    ) -> *mut IParamValueQueue {
        if id.is_null() {
            return std::ptr::null_mut();
        }
        // The queue it already has, if the plugin asks twice.
        let Some((qi, _)) = self.claim(&mut self.used.lock().unwrap(), *id) else {
            return std::ptr::null_mut();
        };
        if !index.is_null() {
            *index = qi as int32;
        }
        self.queues[qi]
            .as_com_ref::<IParamValueQueue>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut())
    }
}

/// An in-memory `IBStream` for component/controller state.
struct MemStream {
    inner: Mutex<(Vec<u8>, usize)>, // (data, cursor)
}

impl MemStream {
    fn empty() -> ComWrapper<MemStream> {
        ComWrapper::new(MemStream {
            inner: Mutex::new((Vec::new(), 0)),
        })
    }
    fn with(data: &[u8]) -> ComWrapper<MemStream> {
        ComWrapper::new(MemStream {
            inner: Mutex::new((data.to_vec(), 0)),
        })
    }
    fn take(wrapper: &ComWrapper<MemStream>) -> Vec<u8> {
        // Direct data access — we own the class, no COM call needed.
        wrapper_data(wrapper).inner.lock().unwrap().0.clone()
    }
}

/// Borrow the Rust data inside one of our own ComWrappers.
fn wrapper_data<C: Class>(w: &ComWrapper<C>) -> &C {
    w
}

impl Class for MemStream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for MemStream {
    unsafe fn read(
        &self,
        buffer: *mut c_void,
        numBytes: int32,
        numBytesRead: *mut int32,
    ) -> tresult {
        let mut g = self.inner.lock().unwrap();
        let (data, pos) = (&g.0, g.1);
        let n = (numBytes.max(0) as usize).min(data.len().saturating_sub(pos));
        if n > 0 && !buffer.is_null() {
            std::ptr::copy_nonoverlapping(data.as_ptr().add(pos), buffer as *mut u8, n);
        }
        g.1 = pos + n;
        if !numBytesRead.is_null() {
            *numBytesRead = n as int32;
        }
        kResultOk
    }
    unsafe fn write(
        &self,
        buffer: *mut c_void,
        numBytes: int32,
        numBytesWritten: *mut int32,
    ) -> tresult {
        let mut g = self.inner.lock().unwrap();
        let n = numBytes.max(0) as usize;
        let pos = g.1;
        if g.0.len() < pos + n {
            g.0.resize(pos + n, 0);
        }
        if n > 0 && !buffer.is_null() {
            g.0[pos..pos + n].copy_from_slice(std::slice::from_raw_parts(buffer as *const u8, n));
        }
        g.1 = pos + n;
        if !numBytesWritten.is_null() {
            *numBytesWritten = n as int32;
        }
        kResultOk
    }
    unsafe fn seek(&self, pos: int64, mode: int32, result: *mut int64) -> tresult {
        let mut g = self.inner.lock().unwrap();
        let len = g.0.len() as i64;
        let cur = g.1 as i64;
        let target = match mode {
            m if m == IStreamSeekMode_::kIBSeekCur as int32 => cur + pos,
            m if m == IStreamSeekMode_::kIBSeekEnd as int32 => len + pos,
            _ => pos,
        }
        .clamp(0, i64::MAX);
        g.1 = target as usize;
        if !result.is_null() {
            *result = target;
        }
        kResultOk
    }
    unsafe fn tell(&self, pos: *mut int64) -> tresult {
        if !pos.is_null() {
            *pos = self.inner.lock().unwrap().1 as int64;
        }
        kResultOk
    }
}

// ---------------------------------------------------------------------------
// instantiation
// ---------------------------------------------------------------------------

/// The parked main-thread half: COM refs for save-time state capture. COM
/// refcounts are atomic, so holding these while the processor runs on the
/// audio thread is sound; state calls stay on the main thread per the spec's
/// threading model.
pub struct Vst3Handle {
    component: ComPtr<IComponent>,
    controller: Option<ComPtr<IEditController>>,
    /// The same two, to be taken apart. There until the drop.
    remains: Option<Vst3Remains>,
    home: Home,
    /// GUI plumbing shared with the per-instance host COM objects.
    gui: Arc<GuiShared>,
    /// What the processor says each parameter is at, its meters included.
    levels: Arc<Levels>,
    /// Messages the component sent from some other thread than this one.
    post: Arc<Post>,
    /// The open editor view, while the plugin's own GUI window is up.
    view: Option<ComPtr<IPlugView>>,
    /// The frame/runloop object handed to every view. Not taken back when one
    /// closes: `setFrame(null)` is allowed, and the wrapper that makes a VST3 of
    /// Conduit's CLAP reads from it. So it is there for as long as the plugin is.
    frame: ComWrapper<Frame>,
    offer: Offer,
}

// SAFETY: the COM pointers are refcounted (atomically) and the interfaces are
// declared Send+Sync by the bindings; we only ever *call* through them from
// the main thread (state save/load + GUI), which is the API's intended model.
unsafe impl Send for Vst3Handle {}

impl Drop for Vst3Handle {
    fn drop(&mut self) {
        self.close_gui();
        self.offer = Offer::default();
        if let Some(remains) = self.remains.take() {
            self.home.send(Box::new(remains));
        }
    }
}

impl Vst3Handle {
    /// Enumerate parameters off the controller (main thread). Names/ranges are
    /// static; the values reflect the current — possibly just-restored — patch,
    /// so callers re-read this after a state load.
    pub fn params(&self) -> Vec<ParamInfo> {
        self.controller
            .as_ref()
            .map(params_from_controller)
            .unwrap_or_default()
    }

    /// See [`PluginHandle::read_params`]. All of them at once: a controller
    /// answers thousands in well under a millisecond.
    pub fn read_params(&self, params: &mut [ParamInfo], skip: &dyn Fn(u32) -> bool) -> usize {
        if let Some(controller) = &self.controller {
            for info in params.iter_mut().filter(|p| !skip(p.id)) {
                // SAFETY: a live controller, on the main thread.
                let value = unsafe { controller.getParamNormalized(info.id) };
                info.value = value.clamp(0.0, 1.0) as f32;
            }
        }
        params.len()
    }

    /// Whether the plugin offers an editor we can embed into an X11 window.
    pub fn has_gui(&mut self) -> bool {
        self.offer.embeds(self.controller.as_ref())
    }

    /// Whether the editor view is currently open (attached to a host window).
    pub fn gui_open(&self) -> bool {
        self.view.is_some()
    }

    /// Attach the plugin's editor view to the given X11 window (main thread).
    /// Returns the view's preferred size in physical pixels, if it reports one.
    ///
    /// # Safety
    ///
    /// `x11_window` must be a valid, live X11 window id that outlives the view
    /// (call [`Self::close_gui`] before the window is destroyed).
    pub unsafe fn open_gui_embedded(
        &mut self,
        x11_window: std::os::raw::c_ulong,
        scale: Option<f64>,
    ) -> Result<Option<(u32, u32)>, String> {
        if self.view.is_some() {
            return Err("editor view already open".into());
        }
        // Whatever moved while nobody was looking, before the view reads it.
        self.catch_up();
        let controller = self
            .controller
            .as_ref()
            .ok_or("plugin has no edit controller")?;
        let view = self
            .offer
            .take(controller)
            .ok_or("plugin has no editor for an X11 window")?;
        // Fresh GUI plumbing per open, so a stale resize/edit from a previous
        // view can't leak into this one. Component-handler edits keep flowing
        // through the same shared state regardless.
        *self.gui.resize.lock().unwrap() = None;
        self.gui.fds.lock().unwrap().clear();
        self.gui.timers.lock().unwrap().clear();
        let frame_ptr = self
            .frame
            .to_com_ptr::<IPlugFrame>()
            .ok_or("frame wrapper has no IPlugFrame")?;
        let _ = view.setFrame(frame_ptr.as_ptr());
        if let (Some(s), Some(scaler)) = (scale, view.cast::<IPlugViewContentScaleSupport>()) {
            let _ = scaler.setContentScaleFactor(s as f32);
        }
        let rc = view.attached(x11_window as *mut c_void, kPlatformTypeX11EmbedWindowID);
        if rc != kResultOk {
            return Err(format!("attached() failed ({rc})"));
        }
        let mut rect = ViewRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let size = (view.getSize(&mut rect) == kResultOk).then(|| {
            (
                (rect.right - rect.left).max(1) as u32,
                (rect.bottom - rect.top).max(1) as u32,
            )
        });
        // The other half of the handshake: the host window *is* this size now
        // (the caller resizes it to what we return), so the view is told. A
        // JUCE editor given a content scale reports the scaled size here but
        // keeps its own child window at the unscaled one until `onSize` says
        // otherwise, and drew a corner of the window with the rest black.
        if size.is_some() {
            let _ = view.onSize(&mut rect);
        }
        // Attaching often triggers an immediate resizeView with this same
        // geometry; the explicit getSize answer supersedes it.
        *self.gui.resize.lock().unwrap() = None;
        self.view = Some(view);
        Ok(size)
    }

    /// Detach and release the editor view (idempotent, main thread). The run
    /// loop registrations are dropped too — a well-behaved plugin unregisters
    /// them in `removed()`, this is the backstop.
    pub fn close_gui(&mut self) {
        if let Some(view) = self.view.take() {
            unsafe {
                let _ = view.removed();
            }
        }
        self.gui.fds.lock().unwrap().clear();
        self.gui.timers.lock().unwrap().clear();
        *self.gui.resize.lock().unwrap() = None;
    }

    /// One tick of the Linux `IRunLoop`: fire due timers and deliver ready
    /// fds (zero-timeout poll). Call once per frame while the GUI is open —
    /// JUCE-style plugins paint from exactly these callbacks. Registration
    /// lists are snapshotted before delivery so a callback that (un)registers
    /// handlers re-entrantly doesn't deadlock.
    pub fn pump_gui(&mut self) {
        // Not only for an open view: what a component sends its controller may
        // be state that the controller is to save.
        self.post.deliver();
        if self.view.is_none() {
            return;
        }
        self.catch_up();
        let due: Vec<ComPtr<ITimerHandler>> = {
            let mut timers = self.gui.timers.lock().unwrap();
            let now = Instant::now();
            timers
                .iter_mut()
                .filter(|t| now >= t.next)
                .map(|t| {
                    t.next = now + t.period;
                    t.handler.clone()
                })
                .collect()
        };
        for t in due {
            unsafe { t.onTimer() };
        }
        let fds: Vec<(ComPtr<IEventHandler>, i32)> = self.gui.fds.lock().unwrap().clone();
        if fds.is_empty() {
            return;
        }
        let mut pollfds: Vec<libc::pollfd> = fds
            .iter()
            .map(|(_, fd)| libc::pollfd {
                fd: *fd,
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        // SAFETY: `pollfds` is a valid initialized slice; zero timeout makes
        // this non-blocking.
        let n = unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as libc::nfds_t, 0) };
        if n <= 0 {
            return;
        }
        for ((handler, fd), pfd) in fds.iter().zip(&pollfds) {
            if pfd.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
                unsafe { handler.onFDIsSet(*fd) };
            }
        }
    }

    /// See [`GuiShared::catch_up`].
    fn catch_up(&mut self) {
        if let Some(controller) = &self.controller {
            self.gui.catch_up(controller, &self.levels, Instant::now());
        }
    }

    /// The host moved a parameter: an undo, a slider in another window. The
    /// controller is told whether or not it has a view, since the next one it
    /// makes draws what it knows.
    pub fn push_param(&mut self, id: u32, value: f32) {
        let told = (self.gui.shown.lock().unwrap()).told(id, value as f64, Instant::now());
        if let (true, Some(controller)) = (told, &self.controller) {
            self.gui.tell(controller, id, value as f64);
        }
    }

    /// The plugin's latest `resizeView` request for its host window (physical
    /// pixels), if any. Draining it also answers the view with `onSize` — the
    /// host-side half of the VST3 resize handshake.
    pub fn take_requested_resize(&mut self) -> Option<(u32, u32)> {
        let (w, h) = self.gui.resize.lock().unwrap().take()?;
        if let Some(view) = &self.view {
            let mut rect = ViewRect {
                left: 0,
                top: 0,
                right: w as int32,
                bottom: h as int32,
            };
            unsafe {
                let _ = view.onSize(&mut rect);
            }
        }
        Some((w, h))
    }

    /// Whether the plugin has said, since last asked, that its values changed.
    pub fn take_stale(&mut self) -> bool {
        self.gui.stale.swap(false, Ordering::AcqRel)
    }

    /// Its latency, if it has said since last asked that it is another.
    pub fn take_latency(&mut self) -> Option<u32> {
        if !self.gui.late.swap(false, Ordering::AcqRel) {
            return None;
        }
        let processor = self.component.cast::<IAudioProcessor>()?;
        // SAFETY: a live component, on the main thread.
        Some(unsafe { processor.getLatencySamples() })
    }

    /// Drain the GUI's `performEdit` stream: (param id, normalized value).
    /// The session routes these through the regular param path, which both
    /// persists them in the model and delivers them to the audio-thread
    /// processor (the controller already applied them to itself).
    pub fn take_gui_edits(&mut self) -> Vec<(u32, f64)> {
        std::mem::take(&mut *self.gui.edits.lock().unwrap())
    }
}

/// Every parameter a controller has, the read-only ones (its meters) and the
/// hidden ones included.
fn every_parameter(c: &ComPtr<IEditController>) -> Vec<ParameterInfo> {
    // SAFETY: a live controller, on the main thread; `ParameterInfo` is plain
    // data the call fills in.
    unsafe {
        (0..c.getParameterCount())
            .filter_map(|i| {
                let mut info: ParameterInfo = std::mem::zeroed();
                (c.getParameterInfo(i, &mut info) == kResultOk).then_some(info)
            })
            .collect()
    }
}

/// Shared param enumeration: normalized 0..1 values (VST3's universal
/// currency), skipping read-only and hidden entries.
fn params_from_controller(c: &ComPtr<IEditController>) -> Vec<ParamInfo> {
    let mut params = Vec::new();
    unsafe {
        for info in every_parameter(c) {
            if info.flags & (ParameterFlags_::kIsReadOnly | ParameterFlags_::kIsHidden) != 0 {
                continue;
            }
            let value = c.getParamNormalized(info.id) as f32;
            let mut p = ParamInfo::new(
                info.id,
                utf16_to_string(&info.title),
                0.0,
                1.0,
                value.clamp(0.0, 1.0),
            )
            .with_default(info.defaultNormalizedValue.clamp(0.0, 1.0) as f32);
            if info.stepCount > 0 {
                p = p.step();
            }
            params.push(p);
        }
    }
    params
}

/// Container framing for the persisted chunk: component + controller streams.
const STATE_MAGIC: &[u8; 4] = b"AV3S";

/// Capture component+controller state into one opaque chunk (main thread).
pub fn save_state(handle: &mut Vst3Handle) -> Option<Vec<u8>> {
    let comp_stream = MemStream::empty();
    let comp_ok = unsafe {
        handle.component.getState(
            comp_stream
                .as_com_ref::<IBStream>()
                .map(|r| r.as_ptr())
                .unwrap_or(std::ptr::null_mut()),
        ) == kResultOk
    };
    if !comp_ok {
        return None;
    }
    let comp = MemStream::take(&comp_stream);

    let mut ctrl = Vec::new();
    if let Some(controller) = &handle.controller {
        let ctrl_stream = MemStream::empty();
        let ok = unsafe {
            controller.getState(
                ctrl_stream
                    .as_com_ref::<IBStream>()
                    .map(|r| r.as_ptr())
                    .unwrap_or(std::ptr::null_mut()),
            ) == kResultOk
        };
        if ok {
            ctrl = MemStream::take(&ctrl_stream);
        }
    }

    let mut out = Vec::with_capacity(12 + comp.len() + ctrl.len());
    out.extend_from_slice(STATE_MAGIC);
    out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
    out.extend_from_slice(&comp);
    out.extend_from_slice(&(ctrl.len() as u32).to_le_bytes());
    out.extend_from_slice(&ctrl);
    Some(out)
}

/// Restore a chunk produced by [`save_state`] (main thread, plugin freshly
/// instantiated). Returns whether the component accepted its stream.
pub fn load_state(handle: &mut Vst3Handle, chunk: &[u8]) -> bool {
    let Some((comp, ctrl)) = parse_state(chunk) else {
        return false;
    };
    let ok;
    // The controller is about to be given values by another road.
    *handle.gui.shown.lock().unwrap() = Shown::default();
    unsafe {
        let s = MemStream::with(comp);
        let p = s
            .as_com_ref::<IBStream>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut());
        ok = handle.component.setState(p) == kResultOk;
        if let Some(controller) = &handle.controller {
            // The controller wants the *component* stream first (parameter
            // snapshot), then its own.
            let s2 = MemStream::with(comp);
            let p2 = s2
                .as_com_ref::<IBStream>()
                .map(|r| r.as_ptr())
                .unwrap_or(std::ptr::null_mut());
            let _ = controller.setComponentState(p2);
            if !ctrl.is_empty() {
                let s3 = MemStream::with(ctrl);
                let p3 = s3
                    .as_com_ref::<IBStream>()
                    .map(|r| r.as_ptr())
                    .unwrap_or(std::ptr::null_mut());
                let _ = controller.setState(p3);
            }
        }
    }
    ok
}

fn parse_state(chunk: &[u8]) -> Option<(&[u8], &[u8])> {
    if chunk.len() < 12 || &chunk[0..4] != STATE_MAGIC {
        return None;
    }
    let comp_len = u32::from_le_bytes(chunk[4..8].try_into().ok()?) as usize;
    let comp = chunk.get(8..8 + comp_len)?;
    let at = 8 + comp_len;
    let ctrl_len = u32::from_le_bytes(chunk.get(at..at + 4)?.try_into().ok()?) as usize;
    let ctrl = chunk.get(at + 4..at + 4 + ctrl_len)?;
    Some((comp, ctrl))
}

/// Instantiate by module + class-uid hex, recovering name/kind from the module
/// (the [`applause_plugin::PluginRef`] resolver path).
pub fn instantiate_vst3_by_uid(
    module: &Path,
    uid: &str,
    sr: f32,
    block: usize,
    outs: bool,
) -> Result<Instantiated, String> {
    let m = load_module(module)?;
    let want = hex_to_tuid(uid).ok_or_else(|| format!("bad VST3 uid {uid:?}"))?;
    let class = classes_of(m)
        .into_iter()
        .find(|c| c.cid == want)
        .ok_or_else(|| format!("class {uid} not found in {module:?}"))?;
    instantiate_vst3(module, uid, &class.name, class.kind, sr, block, outs)
}

/// Instantiate the class `uid` from `module` for `sr`/`block` (main thread).
pub fn instantiate_vst3(
    module: &Path,
    uid: &str,
    name: &str,
    kind: PluginKind,
    sr: f32,
    block: usize,
    outs: bool,
) -> Result<Instantiated, String> {
    let m = load_module(module)?;
    let cid = hex_to_tuid(uid).ok_or_else(|| format!("bad VST3 uid {uid:?}"))?;
    let ctx = host_context();

    unsafe {
        // --- component ---
        let mut obj: *mut c_void = std::ptr::null_mut();
        let clean = crate::clean::memory();
        let rc = m.factory.createInstance(
            cid.as_ptr(),
            IComponent::IID.as_ptr() as *const c_char,
            &mut obj,
        );
        drop(clean);
        if rc != kResultOk || obj.is_null() {
            return Err(format!("createInstance failed ({rc}) for {name}"));
        }
        let component = ComPtr::<IComponent>::from_raw(obj as *mut IComponent)
            .ok_or("component pointer was null")?;
        let rc = component.initialize(ctx.as_ptr() as *mut FUnknown);
        if rc != kResultOk {
            return Err(format!("component initialize failed ({rc}) for {name}"));
        }
        let mut remains = Vst3Remains::initialized(&component);

        let processor = component
            .cast::<IAudioProcessor>()
            .ok_or_else(|| format!("{name} has no IAudioProcessor"))?;
        if processor.canProcessSampleSize(SymbolicSampleSizes_::kSample32 as int32) != kResultTrue
            && processor.canProcessSampleSize(SymbolicSampleSizes_::kSample32 as int32) != kResultOk
        {
            return Err(format!("{name} cannot process 32-bit float"));
        }

        // --- controller: same object (single-component) or a separate class ---
        let post = Post::new();
        let mut controller = component.cast::<IEditController>();
        if controller.is_none() {
            let mut ctrl_cid: TUID = [0; 16];
            if component.getControllerClassId(&mut ctrl_cid) == kResultOk {
                let mut cobj: *mut c_void = std::ptr::null_mut();
                if m.factory.createInstance(
                    ctrl_cid.as_ptr(),
                    IEditController::IID.as_ptr() as *const c_char,
                    &mut cobj,
                ) == kResultOk
                    && !cobj.is_null()
                {
                    if let Some(c) =
                        ComPtr::<IEditController>::from_raw(cobj as *mut IEditController)
                    {
                        if c.initialize(ctx.as_ptr() as *mut FUnknown) == kResultOk {
                            // connect the pair so they can talk
                            let cp1 = component.cast::<IConnectionPoint>();
                            let cp2 = c.cast::<IConnectionPoint>();
                            if let (Some(cp1), Some(cp2)) = (&cp1, &cp2) {
                                remains.link = vst3_link::connect(cp1, cp2, &post);
                            }
                            // hand the controller the component's initial state
                            let s = MemStream::empty();
                            let p = s
                                .as_com_ref::<IBStream>()
                                .map(|r| r.as_ptr())
                                .unwrap_or(std::ptr::null_mut());
                            if component.getState(p) == kResultOk {
                                let s2 = MemStream::with(&MemStream::take(&s));
                                let p2 = s2
                                    .as_com_ref::<IBStream>()
                                    .map(|r| r.as_ptr())
                                    .unwrap_or(std::ptr::null_mut());
                                let _ = c.setComponentState(p2);
                            }
                            controller = Some(c);
                            remains.split = true;
                        }
                    }
                }
            }
        }
        remains.controller = controller.clone();
        let gui = Arc::new(GuiShared::default());
        let handler = ComWrapper::new(Handler {
            shared: Arc::clone(&gui),
        });
        if let Some(c) = &controller {
            let hp = handler
                .to_com_ptr::<IComponentHandler>()
                .ok_or("handler wrapper has no IComponentHandler")?;
            let _ = c.setComponentHandler(hp.as_ptr());
        }
        remains.kept.push(Box::new(handler));
        let frame = ComWrapper::new(Frame {
            shared: Arc::clone(&gui),
        });
        remains.kept.push(Box::new(frame.clone()));

        // --- buses: ask for stereo mains, read back what we actually got ---
        let n_in = component.getBusCount(
            MediaTypes_::kAudio as int32,
            BusDirections_::kInput as int32,
        );
        let n_out = component.getBusCount(
            MediaTypes_::kAudio as int32,
            BusDirections_::kOutput as int32,
        );
        if n_out <= 0 {
            return Err(format!("{name} has no audio output bus"));
        }
        let mut want_in: Vec<SpeakerArrangement> = vec![SpeakerArr::kStereo; n_in.max(0) as usize];
        let mut want_out: Vec<SpeakerArrangement> =
            vec![SpeakerArr::kStereo; n_out.max(0) as usize];
        let _ =
            processor.setBusArrangements(want_in.as_mut_ptr(), n_in, want_out.as_mut_ptr(), n_out);

        let bus_channels = |dir: i32, idx: i32| -> usize {
            let mut arr: SpeakerArrangement = 0;
            if processor.getBusArrangement(dir, idx, &mut arr) == kResultOk && arr != 0 {
                return arr.count_ones() as usize;
            }
            let mut info: BusInfo = std::mem::zeroed();
            if component.getBusInfo(MediaTypes_::kAudio as int32, dir, idx, &mut info) == kResultOk
            {
                return info.channelCount.max(0) as usize;
            }
            0
        };
        let in_channels: Vec<usize> = (0..n_in)
            .map(|i| bus_channels(BusDirections_::kInput as int32, i))
            .collect();
        let out_channels: Vec<usize> = (0..n_out)
            .map(|i| bus_channels(BusDirections_::kOutput as int32, i))
            .collect();

        let names = (0..n_out).map(|i| {
            let mut info: BusInfo = std::mem::zeroed();
            let out = BusDirections_::kOutput as int32;
            match component.getBusInfo(MediaTypes_::kAudio as int32, out, i, &mut info) {
                rc if rc == kResultOk => utf16_to_string(&info.name),
                _ => String::new(),
            }
        });
        let named = crate::outs_named(kind, names);

        // Activate the main buses (and the first event input, if any). Aux buses
        // stay inactive but still get (silent) buffers in ProcessData. The outputs past
        // the first are only woken when one of them is to be heard: a plugin may play
        // something into one that is awake that it plays into the main one otherwise.
        if n_in > 0 {
            let _ = component.activateBus(
                MediaTypes_::kAudio as int32,
                BusDirections_::kInput as int32,
                0,
                1,
            );
        }
        let _ = component.activateBus(
            MediaTypes_::kAudio as int32,
            BusDirections_::kOutput as int32,
            0,
            1,
        );
        for k in (1..n_out).filter(|_| outs && kind == PluginKind::Instrument) {
            let (audio, out) = (MediaTypes_::kAudio as int32, BusDirections_::kOutput as int32);
            let _ = component.activateBus(audio, out, k, 1);
        }
        let n_ev_in = component.getBusCount(
            MediaTypes_::kEvent as int32,
            BusDirections_::kInput as int32,
        );
        if n_ev_in > 0 {
            let _ = component.activateBus(
                MediaTypes_::kEvent as int32,
                BusDirections_::kInput as int32,
                0,
                1,
            );
        }

        // --- processing setup ---
        let mut setup = ProcessSetup {
            processMode: ProcessModes_::kRealtime as int32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
            maxSamplesPerBlock: block.max(1) as int32,
            sampleRate: sr.max(1.0) as f64,
        };
        let rc = processor.setupProcessing(&mut setup);
        if rc != kResultOk {
            return Err(format!("{name}: setupProcessing failed ({rc})"));
        }
        let rc = component.setActive(1);
        if rc != kResultOk {
            return Err(format!("{name}: setActive failed ({rc})"));
        }
        remains.active = true;
        let _ = processor.setProcessing(1);
        let latency = processor.getLatencySamples();

        // --- parameters (normalized 0..1 — VST3's universal currency) ---
        let params = controller
            .as_ref()
            .map(params_from_controller)
            .unwrap_or_default();

        let levels = Arc::new(Levels::new(
            controller.iter().flat_map(every_parameter).map(|i| i.id),
        ));

        let moves = PARAM_PENDING_CAPACITY
            + (controller.as_ref()).map_or(0, |c| c.getParameterCount().max(0) as usize);

        // --- MIDI CC → parameter mapping (VST3 has no CC events) ---
        // A row a channel: a plugin of several parts has a parameter for each.
        let mut cc_map: Vec<Option<ParamID>> = vec![None; CONTROLLERS * usize::from(CHANNELS)];
        if let Some(c) = &controller {
            if let Some(mapping) = c.cast::<IMidiMapping>() {
                for (at, slot) in cc_map.iter_mut().enumerate() {
                    let (channel, cc) = (at / CONTROLLERS, at % CONTROLLERS);
                    let mut pid: ParamID = vst3::Steinberg::Vst::kNoParamId;
                    if mapping.getMidiControllerAssignment(0, channel as i16, cc as i16, &mut pid) == kResultOk
                        && pid != vst3::Steinberg::Vst::kNoParamId
                    {
                        *slot = Some(pid);
                    }
                }
            }
        }

        // The parameters that say which program plays: one for all of it, or one
        // for each channel in turn.
        let picks = |i: &ParameterInfo| i.flags & ParameterFlags_::kIsProgramChange != 0;
        let programs = controller.iter().flat_map(every_parameter).filter(picks);
        let programs = programs.map(|i| (i.id, i.stepCount)).collect();

        // --- scratch buffers + bus descriptors ---
        let mk_bufs = |channels: &[usize]| -> Vec<Vec<Vec<f32>>> {
            channels
                .iter()
                .map(|&ch| vec![vec![0.0f32; block.max(1)]; ch])
                .collect()
        };
        let in_scratch = mk_bufs(&in_channels);
        let out_scratch = mk_bufs(&out_channels);

        let plugin = Vst3Plugin {
            name: name.to_string(),
            kind,
            processor,
            _component: component.clone(),
            in_scratch,
            out_scratch,
            outs: named,
            in_ptrs: in_channels
                .iter()
                .map(|&ch| vec![std::ptr::null_mut(); ch])
                .collect(),
            out_ptrs: out_channels
                .iter()
                .map(|&ch| vec![std::ptr::null_mut(); ch])
                .collect(),
            in_buses: vec![zeroed_bus(); in_channels.len()],
            out_buses: vec![zeroed_bus(); out_channels.len()],
            in_events: EventList::new(),
            out_events: EventList::new(),
            in_changes: ParamChanges::new(moves.min(PARAM_IN_MOST)),
            out_changes: ParamChanges::new(PARAM_OUT_POOL),
            levels: Arc::clone(&levels),
            pending_params: Vec::with_capacity(moves),
            pending_events: Vec::with_capacity(EVENT_CAPACITY),
            cc_map,
            programs,
            params,
            held: Held::default(),
            numbered: Numbered::of(controller.as_ref()),
            pending_all_off: false,
            latency,
            block: block.max(1),
            song: Told::new(),
            context: std::mem::zeroed(),
            sample_rate: f64::from(sr),
            run: 0,
            _half: Arc::clone(&remains.engine),
        };

        Ok(Instantiated {
            plugin: Box::new(plugin),
            handle: Some(PluginHandle::Vst3(Vst3Handle {
                component,
                controller,
                remains: Some(remains),
                home: Home::new(module),
                gui,
                levels,
                post,
                view: None,
                frame,
                offer: Offer::default(),
            })),
        })
    }
}

fn zeroed_bus() -> AudioBusBuffers {
    // SAFETY: AudioBusBuffers is a plain C struct (int + flags + pointer union);
    // all-zeroes is its empty state.
    unsafe { std::mem::zeroed() }
}

// ---------------------------------------------------------------------------
// the audio-thread processor
// ---------------------------------------------------------------------------

/// The `Send` audio-thread half: owns the `IAudioProcessor` ref and the
/// pre-allocated block plumbing. All processing happens on the audio thread;
/// the main thread only touches the plugin through [`Vst3Handle`].
pub struct Vst3Plugin {
    name: String,
    kind: PluginKind,
    processor: ComPtr<IAudioProcessor>,
    /// Kept so the component outlives the processor ref (same object for
    /// single-component plugins, but not guaranteed).
    _component: ComPtr<IComponent>,
    /// Per (bus, channel) sample scratch, sized to the activation block.
    in_scratch: Vec<Vec<Vec<f32>>>,
    out_scratch: Vec<Vec<Vec<f32>>>,
    /// The outputs past the first, for a track that wants one.
    outs: Vec<Out>,
    /// Per-bus channel-pointer arrays (refreshed each block; point into scratch).
    in_ptrs: Vec<Vec<*mut f32>>,
    out_ptrs: Vec<Vec<*mut f32>>,
    in_buses: Vec<AudioBusBuffers>,
    out_buses: Vec<AudioBusBuffers>,
    in_events: ComWrapper<EventList>,
    out_events: ComWrapper<EventList>,
    in_changes: ComWrapper<ParamChanges>,
    out_changes: ComWrapper<ParamChanges>,
    /// Where every parameter is, for the controller on the main thread.
    levels: Arc<Levels>,
    /// Param changes queued by `set_param` since the last block (id, normalized).
    pending_params: Vec<(u32, f64)>,
    /// Note events accumulated for the next block (translated in `process`).
    pending_events: Vec<Event>,
    /// The parameters a program change moves, and how many steps each has.
    programs: Vec<(ParamID, i32)>,
    /// CC/bend/aftertouch → ParamID (from `IMidiMapping`), indexed 0..=129.
    cc_map: Vec<Option<ParamID>>,
    params: Vec<ParamInfo>,
    held: Held,
    numbered: Numbered,
    pending_all_off: bool,
    latency: u32,
    block: usize,
    /// Where the song is, for the next block.
    song: Told,
    /// What the plugin is handed of it: read through a pointer, so kept here.
    context: ProcessContext,
    sample_rate: f64,
    /// Samples processed so far, with the song or without it.
    run: u64,
    /// Last, so that the rest is gone when it is.
    _half: Half,
}

// SAFETY: the raw channel-pointer arrays only ever point into `in_scratch`/
// `out_scratch`, which move with the struct and are re-derived every process
// call; the COM refs are atomically refcounted and the interfaces are declared
// Send+Sync by the bindings.
unsafe impl Send for Vst3Plugin {}

impl Vst3Plugin {
    fn note_event(&mut self, ev: &NoteEvent) -> Option<Event> {
        let mut out: Event = unsafe { std::mem::zeroed() };
        out.busIndex = 0;
        if let Some((channel, turned)) = self.held.hear(ev) {
            for ev in turned.each(0, channel) {
                // Not one it has in common with another channel: that is where it
                // is, and may have been moved by hand since.
                let id = |c| self.turned_by(&ev, c).map(|(id, _)| id);
                let mut others = self.held.in_use().filter(|c| *c != channel);
                if !others.any(|c| id(c) == id(channel)) {
                    self.turn(&ev, channel);
                }
            }
        }
        match *ev {
            NoteEvent::On {
                frame,
                pitch,
                velocity,
                channel,
            } => {
                out.sampleOffset = frame as int32;
                out.r#type = EventTypes_::kNoteOnEvent as u16;
                out.__field0.noteOn = NoteOnEvent {
                    channel: channel.into(),
                    pitch: (pitch & 127) as i16,
                    tuning: 0.0,
                    velocity: velocity.clamp(0.0, 1.0),
                    length: 0,
                    noteId: self.numbered.on(channel, pitch),
                };
                Some(out)
            }
            NoteEvent::Off {
                frame,
                pitch,
                channel,
            } => {
                out.sampleOffset = frame as int32;
                out.r#type = EventTypes_::kNoteOffEvent as u16;
                out.__field0.noteOff = NoteOffEvent {
                    channel: channel.into(),
                    pitch: (pitch & 127) as i16,
                    velocity: self.held.lifted(channel, pitch).unwrap_or(0.0),
                    noteId: self.numbered.off(channel, pitch),
                    tuning: 0.0,
                };
                Some(out)
            }
            NoteEvent::Cc { .. }
            | NoteEvent::PitchBend { .. }
            | NoteEvent::ChannelPressure { .. } => {
                // Channels with one parameter between them move it once.
                let mut before: [Option<ParamID>; CHANNELS as usize] = Default::default();
                for channel in self.held.channels(ev) {
                    let id = self.turned_by(ev, channel).map(|(id, _)| id);
                    if id.is_some() && !before.contains(&id) {
                        self.turn(ev, channel);
                    }
                    before[usize::from(channel)] = id;
                }
                None
            }
            // A program is a parameter too, and says itself that it is one.
            NoteEvent::ProgramChange {
                program, channel, ..
            } => {
                let of = usize::from(channel).min(self.programs.len().saturating_sub(1));
                if let Some(&(id, steps)) = self.programs.get(of) {
                    let last = f64::from(steps.max(1));
                    self.queue_param(id, (f64::from(program) / last).min(1.0));
                }
                None
            }
            NoteEvent::Expression {
                frame,
                pitch,
                which: NoteExpr::Pressure,
                value,
            } => {
                out.sampleOffset = frame as int32;
                out.r#type = EventTypes_::kPolyPressureEvent as u16;
                for channel in self.held.channels(ev) {
                    out.__field0.polyPressure = PolyPressureEvent {
                        channel: channel.into(),
                        pitch: (pitch & 127) as i16,
                        pressure: value.clamp(0.0, 1.0),
                        noteId: self.numbered.number(channel.into(), pitch),
                    };
                    if self.pending_events.len() < self.pending_events.capacity() {
                        self.pending_events.push(out);
                    }
                }
                None
            }
            NoteEvent::Expression { frame, pitch, which, value } => {
                let (typeId, value) = self.numbered.told(which, value)?;
                out.sampleOffset = frame as int32;
                out.r#type = EventTypes_::kNoteExpressionValueEvent as u16;
                for channel in self.held.channels(ev) {
                    let noteId = self.numbered.number(channel, pitch);
                    out.__field0.noteExpressionValue =
                        NoteExpressionValueEvent { typeId, noteId, value };
                    if self.pending_events.len() < self.pending_events.capacity() {
                        self.pending_events.push(out);
                    }
                }
                None
            }
            // Writing for the built-in instruments.
            NoteEvent::Mark { .. } | NoteEvent::Length { .. } | NoteEvent::Slur { .. } => None,
            // Said with its off.
            NoteEvent::Lift { .. } => None,
        }
    }

    /// VST3 has no channel-voice CC events: a controller is a parameter, by the
    /// controller's IMidiMapping. Which, on this channel, and where it goes.
    fn turned_by(&self, ev: &NoteEvent, channel: u8) -> Option<(ParamID, f64)> {
        let (controller, value) = match *ev {
            NoteEvent::Cc {
                controller, value, ..
            } => (controller.into(), f64::from(value) / 127.0),
            NoteEvent::ChannelPressure { value, .. } => (128, f64::from(value) / 127.0),
            NoteEvent::PitchBend { value, .. } => (129, (f64::from(value) + 8192.0) / 16383.0),
            _ => return None,
        };
        let row = usize::from(channel) * CONTROLLERS;
        let id = self.cc_map.get(row + controller).copied().flatten()?;
        Some((id, value.clamp(0.0, 1.0)))
    }

    fn turn(&mut self, ev: &NoteEvent, channel: u8) {
        if let Some((id, value)) = self.turned_by(ev, channel) {
            self.queue_param(id, value);
        }
    }

    fn queue_param(&mut self, id: ParamID, value: f64) {
        if self.pending_params.len() < self.pending_params.capacity() {
            self.pending_params.push((id, value));
        } else {
            // A flood, and nothing played meanwhile: the newest of each.
            let mut all = self.pending_params.iter_mut().rev();
            match all.find(|(of, _)| *of == id) {
                Some(last) => last.1 = value,
                None => return,
            }
        }
        self.show(id, value);
    }

    /// The controller is a separate object and hears nothing of what happens
    /// here unless it is told: an automation lane, a mod wheel, a meter.
    fn show(&self, id: ParamID, value: f64) {
        if let Some(slot) = self.levels.slot(id) {
            self.levels.set(slot, value);
        }
    }
}

impl Plugin for Vst3Plugin {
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
        // Activated at instantiate time for the engine's rate/block.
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
        let n = l.len().min(r.len()).min(self.block);

        // --- events ---
        self.pending_events.clear();
        if self.pending_all_off {
            self.pending_all_off = false;
            let room = EVENT_CAPACITY / 2;
            for ev in self.held.release().take(room) {
                if let Some(e) = self.note_event(&ev) {
                    self.pending_events.push(e);
                }
            }
        }
        for ev in notes {
            if let Some(e) = self.note_event(ev) {
                self.pending_events.push(e);
            }
        }
        {
            let mut evs = wrapper_data(&self.in_events).events.lock().unwrap();
            evs.clear();
            evs.extend(self.pending_events.iter().copied());
        }
        wrapper_data(&self.out_events)
            .events
            .lock()
            .unwrap()
            .clear();

        // --- param changes ---
        let told = wrapper_data(&self.in_changes).fill(&self.pending_params);
        self.pending_params.drain(..told);
        wrapper_data(&self.out_changes).clear();

        // --- audio buffers ---
        let is_effect = self.kind == PluginKind::Effect;
        for (bus, chans) in self.in_scratch.iter_mut().enumerate() {
            let width = chans.len();
            for (ci, ch) in chans.iter_mut().enumerate() {
                let m = n.min(ch.len());
                if bus == 0 && is_effect && width >= 2 && ci < 2 {
                    let src: &[f32] = if ci == 0 { l } else { r };
                    ch[..m].copy_from_slice(&src[..m]);
                } else if bus == 0 && is_effect && width == 1 {
                    // mono main input: downmix
                    for i in 0..m {
                        ch[i] = (l[i] + r[i]) * 0.5;
                    }
                } else {
                    ch[..m].iter_mut().for_each(|s| *s = 0.0);
                }
            }
        }
        for chans in self.out_scratch.iter_mut() {
            for ch in chans.iter_mut() {
                let m = n.min(ch.len());
                ch[..m].iter_mut().for_each(|s| *s = 0.0);
            }
        }

        // (re)derive the pointer arrays + bus structs
        for (bus, chans) in self.in_scratch.iter_mut().enumerate() {
            for (ci, ch) in chans.iter_mut().enumerate() {
                self.in_ptrs[bus][ci] = ch.as_mut_ptr();
            }
            self.in_buses[bus].numChannels = chans.len() as int32;
            self.in_buses[bus].silenceFlags = 0;
            self.in_buses[bus].__field0.channelBuffers32 = self.in_ptrs[bus].as_mut_ptr();
        }
        for (bus, chans) in self.out_scratch.iter_mut().enumerate() {
            for (ci, ch) in chans.iter_mut().enumerate() {
                self.out_ptrs[bus][ci] = ch.as_mut_ptr();
            }
            self.out_buses[bus].numChannels = chans.len() as int32;
            self.out_buses[bus].silenceFlags = 0;
            self.out_buses[bus].__field0.channelBuffers32 = self.out_ptrs[bus].as_mut_ptr();
        }

        let mut data: ProcessData = unsafe { std::mem::zeroed() };
        data.processMode = ProcessModes_::kRealtime as int32;
        data.symbolicSampleSize = SymbolicSampleSizes_::kSample32 as int32;
        data.numSamples = n as int32;
        data.numInputs = self.in_buses.len() as int32;
        data.numOutputs = self.out_buses.len() as int32;
        data.inputs = self.in_buses.as_mut_ptr();
        data.outputs = self.out_buses.as_mut_ptr();
        data.inputParameterChanges = self
            .in_changes
            .as_com_ref::<IParameterChanges>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut());
        data.outputParameterChanges = self
            .out_changes
            .as_com_ref::<IParameterChanges>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut());
        data.inputEvents = self
            .in_events
            .as_com_ref::<IEventList>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut());
        data.outputEvents = self
            .out_events
            .as_com_ref::<IEventList>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut());
        data.processContext = match self.song.all().first() {
            Some(at) => {
                self.context = vst3_context(at, self.sample_rate, self.run);
                &mut self.context
            }
            None => std::ptr::null_mut(), // nobody said
        };
        self.song.clear();
        self.run += n as u64;

        // SAFETY: buffers/pointers built above are valid for this call; the
        // plugin is activated and processing (instantiate guarantees it).
        let _ = unsafe { self.processor.process(&mut data) };
        wrapper_data(&self.out_changes).ends(|id, value| self.show(id, value));

        for (place, &id) in outs.ids().iter().enumerate() {
            let [l, r] = outs.at(place);
            let (left, right) = match self.out_scratch.get(usize::from(id)).map(Vec::as_slice) {
                Some([mono]) => (mono, mono),
                Some([left, right, ..]) => (left, right),
                _ => continue,
            };
            l[..n].copy_from_slice(&left[..n]);
            r[..n].copy_from_slice(&right[..n]);
        }

        // --- main output bus → the stereo engine bus ---
        match self.out_scratch.first() {
            Some(chans) if chans.len() >= 2 => {
                l[..n].copy_from_slice(&chans[0][..n]);
                r[..n].copy_from_slice(&chans[1][..n]);
            }
            Some(chans) if chans.len() == 1 => {
                l[..n].copy_from_slice(&chans[0][..n]);
                r[..n].copy_from_slice(&chans[0][..n]);
            }
            _ => {
                if self.kind == PluginKind::Instrument {
                    l[..n].iter_mut().for_each(|s| *s = 0.0);
                    r[..n].iter_mut().for_each(|s| *s = 0.0);
                }
            }
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.params.clone()
    }

    /// Queue a normalized value; the next `process` delivers it through the
    /// input `IParameterChanges` at frame 0 (the processor is the audio-thread
    /// authority; the controller is only consulted at instantiate time).
    fn set_param(&mut self, id: u32, value: f32) {
        self.queue_param(id, (value as f64).clamp(0.0, 1.0));
        if let Some(p) = self.params.iter_mut().find(|p| p.id == id) {
            p.value = value.clamp(0.0, 1.0);
        }
    }

    fn all_notes_off(&mut self) {
        self.pending_all_off = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vst3::Steinberg::kInvalidArgument;

    const SR: f32 = 48_000.0;
    const BLOCK: usize = 512;

    /// Scan offers well-formed descs (skips on a machine without VST3s).
    #[test]
    fn scan_offers_wellformed_descs() {
        let _alone = crate::real_plugins::alone();
        let found = scan_vst3();
        if found.is_empty() {
            eprintln!("no VST3 plugins installed — skipping");
            return;
        }
        for d in &found {
            assert!(!d.name.is_empty());
            match &d.key {
                PluginKey::Vst3 { module, uid } => {
                    assert!(module.exists());
                    assert_eq!(uid.len(), 32, "uid must be 32 hex chars: {uid}");
                    assert!(hex_to_tuid(uid).is_some());
                }
                other => panic!("scan_vst3 returned a non-VST3 key: {other:?}"),
            }
        }
        eprintln!("{} VST3 classes found", found.len());
    }

    fn instantiate_first(kind: PluginKind, prefer: &[&str]) -> Option<(PluginDesc, Instantiated)> {
        let mut found: Vec<PluginDesc> =
            scan_vst3().into_iter().filter(|d| d.kind == kind).collect();
        found.sort_by_key(|d| {
            prefer
                .iter()
                .position(|p| d.name.contains(p))
                .unwrap_or(prefer.len())
        });
        for d in found {
            let PluginKey::Vst3 { module, uid } = d.key.clone() else {
                continue;
            };
            match instantiate_vst3(&module, &uid, &d.name, d.kind, SR, BLOCK, false) {
                Ok(inst) => return Some((d, inst)),
                Err(e) => eprintln!("skip '{}': {e}", d.name),
            }
        }
        None
    }

    /// A plugin of two halves never was, and the rest were, but not terminated:
    /// a second Surge XT Effects in the place of one like it ended the program.
    #[test]
    fn a_plugin_nobody_has_any_more_is_destroyed() {
        use crate::ending::tests::{left, settle};
        let _alone = crate::real_plugins::alone();
        let mut found = scan_vst3();
        found.sort_by_key(|d| !d.name.contains("Surge XT Effects"));
        for desc in found.iter().take(4) {
            let before = left();
            let mut made = 0;
            for _ in 0..3 {
                let Ok(mut got) = crate::instantiate_desc(desc, SR, BLOCK) else {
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

    /// Host a real VST3 effect: instantiate, push audio through, expect the
    /// call to complete and yield finite samples.
    #[test]
    fn hosts_a_real_vst3_effect_if_present() {
        let _alone = crate::real_plugins::alone();
        let Some((desc, mut got)) = instantiate_first(PluginKind::Effect, &["3Band EQ", "ACE"])
        else {
            eprintln!("no VST3 effect installed — skipping");
            return;
        };
        assert!(got.handle.is_some(), "VST3 parks a state handle");
        let p = &mut got.plugin;
        let mut l = [0.25f32; BLOCK];
        let mut r = [0.25f32; BLOCK];
        for _ in 0..4 {
            p.process(&mut l, &mut r, &[]);
        }
        assert!(
            l.iter().chain(r.iter()).all(|s| s.is_finite()),
            "'{}' produced non-finite output",
            desc.name
        );
        eprintln!("effect '{}' processed OK (l[0]={})", desc.name, l[0]);
    }

    /// Host a real VST3 instrument: note-on should produce audio within a few
    /// blocks.
    #[test]
    fn hosts_a_real_vst3_instrument_if_present() {
        let _alone = crate::real_plugins::alone();
        let Some((desc, mut got)) =
            instantiate_first(PluginKind::Instrument, &["Dexed", "Odin", "Surge"])
        else {
            eprintln!("no VST3 instrument installed — skipping");
            return;
        };
        let p = &mut got.plugin;
        let mut peak = 0.0f32;
        for b in 0..32 {
            let mut l = [0.0f32; BLOCK];
            let mut r = [0.0f32; BLOCK];
            let notes: &[NoteEvent] = if b == 0 {
                &[NoteEvent::On {
                    frame: 0,
                    pitch: 60,
                    velocity: 1.0,
                    channel: 0,
                }]
            } else {
                &[]
            };
            p.process(&mut l, &mut r, notes);
            for s in l.iter().chain(r.iter()) {
                peak = peak.max(s.abs());
            }
        }
        assert!(
            peak > 0.001,
            "'{}' should be audible after note-on, peak={peak}",
            desc.name
        );
        eprintln!("instrument '{}' peak={peak}", desc.name);
    }

    /// A GUI's `performEdit` (here: called through the real COM vtable, as
    /// the plugin's editor would) lands in `take_gui_edits` — the host half
    /// of the edit path the session routes into its param stream.
    #[test]
    fn perform_edit_flows_to_take_gui_edits() {
        let _alone = crate::real_plugins::alone();
        let Some((_, mut got)) =
            instantiate_first(PluginKind::Instrument, &["Dexed", "Odin", "Surge"])
        else {
            eprintln!("no VST3 instrument installed — skipping");
            return;
        };
        let Some(PluginHandle::Vst3(mut handle)) = got.handle.take() else {
            panic!("VST3 instantiate returned no Vst3 handle");
        };
        let kept = &handle.remains.as_ref().unwrap().kept;
        let handler = kept
            .iter()
            .find_map(|k| k.downcast_ref::<ComWrapper<Handler>>());
        let handler = handler.unwrap();
        let hp = handler.to_com_ptr::<IComponentHandler>().unwrap();
        unsafe {
            assert_eq!(hp.beginEdit(3), kResultOk);
            assert_eq!(hp.performEdit(3, 0.25), kResultOk);
            assert_eq!(hp.performEdit(3, 0.75), kResultOk);
            assert_eq!(hp.endEdit(3), kResultOk);
        }
        assert_eq!(handle.take_gui_edits(), vec![(3, 0.25), (3, 0.75)]);
        assert!(handle.take_gui_edits().is_empty(), "drain must consume");
    }

    /// A controller written in Rust: it notes what it is told, and reports
    /// each thing it is told as an edit, as some do.
    #[derive(Default)]
    struct Controller {
        told: Mutex<Vec<(u32, f64)>>,
        handler: Mutex<Option<ComPtr<IComponentHandler>>>,
    }

    impl Class for Controller {
        type Interfaces = (IEditController,);
    }

    impl IPluginBaseTrait for Controller {
        unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
            kResultOk
        }
        unsafe fn terminate(&self) -> tresult {
            kResultOk
        }
    }

    impl IEditControllerTrait for Controller {
        unsafe fn setParamNormalized(&self, id: ParamID, value: ParamValue) -> tresult {
            self.told.lock().unwrap().push((id, value));
            if let Some(h) = &*self.handler.lock().unwrap() {
                h.performEdit(id, value);
            }
            kResultOk
        }
        unsafe fn setComponentHandler(&self, handler: *mut IComponentHandler) -> tresult {
            *self.handler.lock().unwrap() = ComRef::from_raw(handler).map(|h| h.to_com_ptr());
            kResultOk
        }
        unsafe fn setComponentState(&self, _: *mut IBStream) -> tresult {
            kResultOk
        }
        unsafe fn setState(&self, _: *mut IBStream) -> tresult {
            kResultOk
        }
        unsafe fn getState(&self, _: *mut IBStream) -> tresult {
            kResultOk
        }
        unsafe fn getParameterCount(&self) -> int32 {
            0
        }
        unsafe fn getParameterInfo(&self, _: int32, _: *mut ParameterInfo) -> tresult {
            kInvalidArgument
        }
        unsafe fn getParamStringByValue(
            &self,
            _: ParamID,
            _: ParamValue,
            _: *mut String128,
        ) -> tresult {
            kInvalidArgument
        }
        unsafe fn getParamValueByString(
            &self,
            _: ParamID,
            _: *mut char16,
            _: *mut ParamValue,
        ) -> tresult {
            kInvalidArgument
        }
        unsafe fn normalizedParamToPlain(&self, _: ParamID, value: ParamValue) -> ParamValue {
            value
        }
        unsafe fn plainParamToNormalized(&self, _: ParamID, value: ParamValue) -> ParamValue {
            value
        }
        unsafe fn getParamNormalized(&self, _: ParamID) -> ParamValue {
            0.0
        }
        unsafe fn createView(&self, _: *const c_char) -> *mut IPlugView {
            std::ptr::null_mut()
        }
    }

    /// The whole road of a VST3 meter: the plugin writes it to its output
    /// changes while it processes, and its controller hears where it ended up.
    #[test]
    fn a_meter_the_processor_moves_reaches_the_controller() {
        const METER: u32 = 70_000;
        let levels = Levels::new([1, METER]);
        let gui = Arc::new(GuiShared::default());
        let controller = ComWrapper::new(Controller::default());
        let handler = ComWrapper::new(Handler {
            shared: Arc::clone(&gui),
        });
        let c = controller.to_com_ptr::<IEditController>().unwrap();
        let h = handler.to_com_ptr::<IComponentHandler>().unwrap();
        unsafe { c.setComponentHandler(h.as_ptr()) };

        let out = ParamChanges::new(PARAM_OUT_POOL);
        let changes = out.to_com_ptr::<IParameterChanges>().unwrap();
        let process = |points: i32| {
            out.clear();
            unsafe {
                let queue = changes.addParameterData(&METER, std::ptr::null_mut());
                let queue = ComRef::from_raw(queue).unwrap();
                for n in 1..=points {
                    queue.addPoint(n, n as f64 / 100.0, std::ptr::null_mut());
                }
            }
            out.ends(|id, value| levels.set(levels.slot(id).unwrap(), value));
        };
        // More points than a queue keeps, in two blocks of one frame — and,
        // being `process`, without allocating for them.
        let (_, report) = applause_rt::alloc::count_allocs(|| {
            process(100);
            process(40);
        });
        assert_eq!(report.count, 0, "{report}");

        let t0 = Instant::now();
        gui.catch_up(&c, &levels, t0);
        // Nearly every frame of an open editor has nothing new in it.
        let (_, report) = applause_rt::alloc::count_allocs(|| gui.catch_up(&c, &levels, t0));
        assert_eq!(report.count, 0, "{report}");
        assert_eq!(*controller.told.lock().unwrap(), vec![(METER, 0.4)]);
        assert!(gui.edits.lock().unwrap().is_empty(), "nobody turned it");

        // A knob in the editor is turned: an edit, and the processor's echo of
        // an earlier one does not pull it back.
        controller.told.lock().unwrap().clear();
        unsafe {
            h.performEdit(1, 0.2);
            h.performEdit(1, 0.3);
            h.performEdit(1, 0.3);
        }
        assert_eq!(*gui.edits.lock().unwrap(), vec![(1, 0.2), (1, 0.3)]);
        levels.set(levels.slot(1).unwrap(), 0.2);
        gui.catch_up(&c, &levels, Instant::now());
        assert!(controller.told.lock().unwrap().is_empty());
    }

    /// A plugin asks for a queue by id for each of its meters in every block,
    /// on the audio thread. Looking through the queues already taken made 256
    /// of them cost 150 us a block.
    #[test]
    fn a_hundred_meters_cost_a_hundred_times_one() {
        let out = ParamChanges::new(PARAM_OUT_POOL);
        let changes = out.to_com_ptr::<IParameterChanges>().unwrap();
        // The best of many, per meter, in nanoseconds.
        let each = |meters: u32| {
            let best = (0..200).map(|_| {
                out.clear();
                let t = Instant::now();
                for id in 0..meters {
                    // SAFETY: `out` outlives the pointer it hands back.
                    let queue = unsafe { changes.addParameterData(&(id * 7), &mut 0) };
                    assert!(!queue.is_null());
                }
                t.elapsed()
            });
            best.min().unwrap().as_nanos() as f64 / meters as f64
        };
        let (few, many) = (each(16), each(PARAM_OUT_POOL as u32));
        println!("a queue for a meter: {few:.0} ns of 16, {many:.0} ns of {PARAM_OUT_POOL}");
        assert!(many < few * 4.0, "{few} ns each became {many}");
    }

    #[test]
    fn a_parameter_has_one_queue_a_block_however_often_it_is_asked_for() {
        let out = ParamChanges::new(4);
        for block in 0..3 {
            out.clear();
            let mut used = out.used.lock().unwrap();
            // The second and third land on one place of the eight.
            for (i, id) in [5, 1 << 20, 1 << 21, 9].into_iter().enumerate() {
                assert_eq!(out.claim(&mut used, id), Some((i, true)), "block {block}");
                assert_eq!(out.claim(&mut used, id), Some((i, false)));
            }
            assert_eq!(out.claim(&mut used, 77), None, "there are four");
            assert_eq!(out.claim(&mut used, 9), Some((3, false)));
        }
    }

    /// The editor-view probe answers without attaching (headless-safe): a
    /// view is created, checked for X11 support, and released.
    #[test]
    fn gui_probe_reports_capability_if_present() {
        let _alone = crate::real_plugins::alone();
        let Some((desc, mut got)) =
            instantiate_first(PluginKind::Instrument, &["Dexed", "Odin", "Surge"])
        else {
            eprintln!("no VST3 instrument installed — skipping");
            return;
        };
        let Some(PluginHandle::Vst3(mut handle)) = got.handle.take() else {
            panic!("VST3 instantiate returned no Vst3 handle");
        };
        let has = handle.has_gui();
        assert!(!handle.gui_open(), "probe must not leave a view open");
        assert!(handle.take_gui_edits().is_empty());
        eprintln!("'{}' has_gui={has}", desc.name);
    }

    /// State save/load round-trips through the parked handle.
    #[test]
    fn state_round_trips_if_present() {
        let _alone = crate::real_plugins::alone();
        let Some((desc, mut got)) = instantiate_first(PluginKind::Effect, &["3Band EQ", "ACE"])
            .or_else(|| instantiate_first(PluginKind::Instrument, &["Dexed"]))
        else {
            eprintln!("no VST3 plugin installed — skipping");
            return;
        };
        let Some(mut handle) = got.handle.take().and_then(PluginHandle::into_vst3) else {
            panic!("VST3 must park a handle");
        };
        let Some(chunk) = save_state(&mut handle) else {
            eprintln!("'{}' refused getState — skipping", desc.name);
            return;
        };
        assert!(chunk.len() >= 12, "chunk should carry framing + data");
        assert!(
            load_state(&mut handle, &chunk),
            "'{}' rejected its own state",
            desc.name
        );
        eprintln!(
            "state round-trip OK on '{}' ({} bytes)",
            desc.name,
            chunk.len()
        );
    }

    /// uid hex round-trips.
    #[test]
    fn uid_hex_round_trips() {
        let t: TUID = [
            0x01u8 as c_char,
            0x23u8 as c_char,
            0x45u8 as c_char,
            0x67u8 as c_char,
            0x89u8 as c_char,
            0xabu8 as c_char,
            0xcdu8 as c_char,
            0xefu8 as c_char,
            0x00,
            0x11u8 as c_char,
            0x22u8 as c_char,
            0x33u8 as c_char,
            0x44u8 as c_char,
            0x55u8 as c_char,
            0x66u8 as c_char,
            0x77u8 as c_char,
        ];
        let hex = tuid_to_hex(&t);
        assert_eq!(hex, "0123456789abcdef0011223344556677");
        assert_eq!(hex_to_tuid(&hex), Some(t));
    }
}
