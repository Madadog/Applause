//! **A CLAP plugin that is not installed anywhere**, and writes down what is
//! asked of it and on which thread: for what a real one can only show by
//! crashing.
//!
//! It also does as it is told, through its parameters ([`GAIN`], [`ORDER`]):
//! plays, and crashes, hangs, is late or says things that are not so. For the
//! tests of plugins in processes of their own (`apart/tests.rs`).

use std::ffi::{c_char, c_void, CStr};
use std::ptr::null;
use std::sync::Mutex;
use std::thread::ThreadId;

use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::{
    clap_event_header, clap_event_param_value, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_NOTE_OFF,
    CLAP_EVENT_NOTE_ON, CLAP_EVENT_PARAM_VALUE,
};
use clap_sys::ext::audio_ports::{
    clap_audio_port_info, clap_plugin_audio_ports, CLAP_EXT_AUDIO_PORTS,
};
use clap_sys::ext::gui::{clap_plugin_gui, clap_window, CLAP_EXT_GUI, CLAP_WINDOW_API_X11};
use clap_sys::ext::latency::{clap_plugin_latency, CLAP_EXT_LATENCY};
use clap_sys::ext::params::{clap_param_info, clap_plugin_params, CLAP_EXT_PARAMS};
use clap_sys::ext::state::{clap_plugin_state, CLAP_EXT_STATE};
use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
use clap_sys::host::clap_host;
use clap_sys::plugin::{clap_plugin, clap_plugin_descriptor};
use clap_sys::process::{clap_process, clap_process_status, CLAP_PROCESS_CONTINUE};
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::CLAP_VERSION;

use super::*;
use crate::ending::tests::settle;

static SAID: Mutex<Vec<(&str, ThreadId)>> = Mutex::new(Vec::new());
/// One test at a time: there is one log.
static TURN: Mutex<()> = Mutex::new(());

fn say(what: &'static str) {
    let here = std::thread::current().id();
    SAID.lock().unwrap().push((what, here));
}

/// What has been said since this was last asked.
fn said() -> Vec<(&'static str, ThreadId)> {
    std::mem::take(&mut *SAID.lock().unwrap())
}

const ID: &CStr = c"stand.in";

/// What is played is the input times this, half the side-chain, the
/// [patch](order::PATCH), and a tenth for every note that is down.
pub(crate) const GAIN: u32 = 1;
/// One of [`order`].
pub(crate) const ORDER: u32 = 2;
/// How many milliseconds each block takes it from now on.
pub(crate) const SLOW: u32 = 3;

pub(crate) mod order {
    pub const CRASH: f32 = 1.0;
    pub const HANG: f32 = 2.0;
    pub const ABORT: f32 = 3.0;
    /// Change what is in its state and not in any parameter, and say that a
    /// parameter moved, as an editor does.
    pub const PATCH: f32 = 4.0;
    /// Say that more parameters moved than anybody can have.
    pub const LIE: f32 = 5.0;
    /// When it is next told to open its editor.
    pub const CRASH_OPENING: f32 = 6.0;
    pub const HANG_OPENING: f32 = 7.0;
}

/// What one of them has in it.
struct Inner {
    gain: f32,
    patch: f32,
    slow: u64,
    down: i32,
    opening: f32,
}

unsafe fn inner<'a>(plugin: *const clap_plugin) -> &'a mut Inner {
    &mut *(*plugin).plugin_data.cast()
}

fn crash() {
    // SAFETY: none. That is the idea.
    unsafe { std::ptr::null_mut::<u32>().write_volatile(1) };
}

fn hang() {
    loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

struct Shared<T>(T);
// SAFETY: plain pointers to statics, never written.
unsafe impl<T> Sync for Shared<T> {}

static DESCRIPTOR: Shared<clap_plugin_descriptor> = Shared(clap_plugin_descriptor {
    clap_version: CLAP_VERSION,
    id: ID.as_ptr(),
    name: c"Stand-in".as_ptr(),
    vendor: null(),
    url: null(),
    manual_url: null(),
    support_url: null(),
    version: null(),
    description: null(),
    features: &NO_FEATURES.0,
});
static NO_FEATURES: Shared<*const c_char> = Shared(null());

static FACTORY: clap_plugin_factory = clap_plugin_factory {
    get_plugin_count: Some(count),
    get_plugin_descriptor: Some(descriptor),
    create_plugin: Some(create),
};
unsafe extern "C" fn count(_: *const clap_plugin_factory) -> u32 {
    1
}
unsafe extern "C" fn descriptor(
    _: *const clap_plugin_factory,
    _: u32,
) -> *const clap_plugin_descriptor {
    &DESCRIPTOR.0
}
unsafe extern "C" fn create(
    _: *const clap_plugin_factory,
    _: *const clap_host,
    _: *const c_char,
) -> *const clap_plugin {
    Box::into_raw(Box::new(clap_plugin {
        desc: &DESCRIPTOR.0,
        plugin_data: Box::into_raw(Box::new(Inner {
            gain: 1.0,
            patch: 0.0,
            slow: 0,
            down: 0,
            opening: 0.0,
        }))
        .cast(),
        init: Some(yes),
        destroy: Some(destroy),
        activate: Some(activate),
        deactivate: Some(deactivate),
        start_processing: Some(yes),
        stop_processing: Some(stop),
        reset: Some(nothing),
        process: Some(process),
        get_extension: Some(extension),
        on_main_thread: Some(nothing),
    }))
}

unsafe extern "C" fn nothing(_: *const clap_plugin) {}
unsafe extern "C" fn yes(_: *const clap_plugin) -> bool {
    true
}
unsafe extern "C" fn activate(_: *const clap_plugin, _: f64, _: u32, _: u32) -> bool {
    true
}
unsafe extern "C" fn process(
    plugin: *const clap_plugin,
    process: *const clap_process,
) -> clap_process_status {
    let (it, p) = (inner(plugin), &*process);
    let events = &*p.in_events;
    for i in 0..events.size.map_or(0, |size| size(events)) {
        let Some(event) = events.get.map(|get| get(events, i)) else {
            break;
        };
        if (*event).space_id != CLAP_CORE_EVENT_SPACE_ID {
            continue;
        }
        match (*event).type_ {
            CLAP_EVENT_NOTE_ON => it.down += 1,
            CLAP_EVENT_NOTE_OFF => it.down -= 1,
            CLAP_EVENT_PARAM_VALUE => {
                let moved = &*event.cast::<clap_event_param_value>();
                obey(it, moved.param_id, moved.value as f32, p);
            }
            _ => {}
        }
    }
    if it.slow > 0 {
        std::thread::sleep(std::time::Duration::from_millis(it.slow));
    }
    let frames = p.frames_count as usize;
    let (ins, to) = (p.audio_inputs, &*p.audio_outputs);
    for c in 0..2 {
        let from = std::slice::from_raw_parts(*(*ins).data32.add(c), frames);
        let key = std::slice::from_raw_parts(*(*ins.add(1)).data32.add(c), frames);
        let to = std::slice::from_raw_parts_mut(*to.data32.add(c), frames);
        for (to, (from, key)) in to.iter_mut().zip(from.iter().zip(key)) {
            *to = from * it.gain + key * 0.5 + it.patch + it.down as f32 * 0.1;
        }
    }
    // How many keys are down, in its second output.
    let second = &*p.audio_outputs.add(1);
    for c in 0..second.channel_count as usize {
        let to = std::slice::from_raw_parts_mut(*second.data32.add(c), frames);
        to.fill(it.down as f32 * (c + 1) as f32);
    }
    CLAP_PROCESS_CONTINUE
}

unsafe fn obey(it: &mut Inner, id: u32, value: f32, p: &clap_process) {
    let moved = |id| {
        let event = clap_event_param_value {
            header: clap_event_header {
                size: size_of::<clap_event_param_value>() as u32,
                time: 0,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_PARAM_VALUE,
                flags: 0,
            },
            param_id: id,
            cookie: std::ptr::null_mut(),
            note_id: -1,
            port_index: -1,
            channel: -1,
            key: -1,
            value: 0.5,
        };
        let out = &*p.out_events;
        if let Some(push) = out.try_push {
            push(out, &event.header);
        }
    };
    match (id, value) {
        (GAIN, _) => it.gain = value,
        (SLOW, _) => it.slow = value as u64,
        (ORDER, order::CRASH) => crash(),
        (ORDER, order::HANG) => hang(),
        (ORDER, order::ABORT) => std::process::abort(),
        (ORDER, order::PATCH) => {
            it.patch = 0.25;
            moved(GAIN);
        }
        (ORDER, order::LIE) => (0..100_000).for_each(moved),
        (ORDER, _) => it.opening = value,
        _ => {}
    }
}
unsafe extern "C" fn stop(_: *const clap_plugin) {
    say("stopped");
}
unsafe extern "C" fn deactivate(_: *const clap_plugin) {
    say("deactivated");
}
unsafe extern "C" fn destroy(plugin: *const clap_plugin) {
    say("destroyed");
    let plugin = Box::from_raw(plugin.cast_mut());
    drop(Box::from_raw(plugin.plugin_data.cast::<Inner>()));
}
unsafe extern "C" fn extension(_: *const clap_plugin, id: *const c_char) -> *const c_void {
    match CStr::from_ptr(id) {
        id if id == CLAP_EXT_GUI => (&raw const GUI).cast(),
        id if id == CLAP_EXT_STATE => (&raw const STATE).cast(),
        id if id == CLAP_EXT_PARAMS => (&raw const PARAMS).cast(),
        id if id == CLAP_EXT_AUDIO_PORTS => (&raw const PORTS).cast(),
        id if id == CLAP_EXT_LATENCY => (&raw const LATENCY).cast(),
        _ => null(),
    }
}

static LATENCY: clap_plugin_latency = clap_plugin_latency { get: Some(latency) };
unsafe extern "C" fn latency(_: *const clap_plugin) -> u32 {
    7
}

/// Two stereo ports each way: the second in is the side-chain, and the second out is the
/// one that can be had apart.
static PORTS: clap_plugin_audio_ports = clap_plugin_audio_ports {
    count: Some(ports),
    get: Some(port),
};
unsafe extern "C" fn ports(_: *const clap_plugin, _: bool) -> u32 {
    2
}
unsafe extern "C" fn port(
    _: *const clap_plugin,
    k: u32,
    _: bool,
    info: *mut clap_audio_port_info,
) -> bool {
    (*info).id = k;
    (*info).name = [0; 256];
    if k == 1 {
        let name = [b'K', b'i', b't'].map(|c| c as c_char);
        (&mut (*info).name)[..3].copy_from_slice(&name);
    }
    (*info).flags = 0;
    (*info).channel_count = 2;
    (*info).port_type = null();
    (*info).in_place_pair = u32::MAX;
    true
}

static PARAMS: clap_plugin_params = clap_plugin_params {
    count: Some(params),
    get_info: Some(param),
    get_value: Some(value),
    value_to_text: None,
    text_to_value: None,
    flush: None,
};
unsafe extern "C" fn params(_: *const clap_plugin) -> u32 {
    3
}
unsafe extern "C" fn param(_: *const clap_plugin, k: u32, info: *mut clap_param_info) -> bool {
    (*info).id = k + 1;
    (*info).flags = 0;
    (*info).cookie = std::ptr::null_mut();
    (*info).name = [0; 256];
    (*info).name[0] = b'A' as c_char + k as c_char;
    (*info).module = [0; 1024];
    (*info).min_value = 0.0;
    (*info).max_value = 1000.0;
    (*info).default_value = 1.0;
    true
}
unsafe extern "C" fn value(plugin: *const clap_plugin, id: u32, out: *mut f64) -> bool {
    *out = match id {
        GAIN => inner(plugin).gain.into(),
        _ => 0.0,
    };
    true
}

/// Its gain and its patch.
static STATE: clap_plugin_state = clap_plugin_state {
    save: Some(save),
    load: Some(load),
};
unsafe extern "C" fn save(plugin: *const clap_plugin, to: *const clap_ostream) -> bool {
    let it = inner(plugin);
    let mut both = [0u8; 8];
    both[..4].copy_from_slice(&it.gain.to_le_bytes());
    both[4..].copy_from_slice(&it.patch.to_le_bytes());
    let write = (*to).write.unwrap();
    write(to, both.as_ptr().cast(), 8) == 8
}
unsafe extern "C" fn load(plugin: *const clap_plugin, from: *const clap_istream) -> bool {
    let mut both = [0u8; 8];
    let read = (*from).read.unwrap();
    if read(from, both.as_mut_ptr().cast(), 8) != 8 {
        return false;
    }
    let it = inner(plugin);
    it.gain = f32::from_le_bytes(both[..4].try_into().unwrap());
    it.patch = f32::from_le_bytes(both[4..].try_into().unwrap());
    true
}

/// Opens in a window it is given, and says no when it is told to show.
static GUI: clap_plugin_gui = clap_plugin_gui {
    is_api_supported: Some(embeds),
    get_preferred_api: None,
    create: Some(make),
    destroy: Some(unmake),
    set_scale: None,
    get_size: None,
    can_resize: None,
    get_resize_hints: None,
    adjust_size: None,
    set_size: None,
    set_parent: Some(parent),
    set_transient: None,
    suggest_title: None,
    show: Some(no),
    hide: Some(yes),
};
unsafe extern "C" fn embeds(_: *const clap_plugin, api: *const c_char, floats: bool) -> bool {
    CStr::from_ptr(api) == CLAP_WINDOW_API_X11 && !floats
}
unsafe extern "C" fn make(_: *const clap_plugin, _: *const c_char, _: bool) -> bool {
    say("editor made");
    true
}
unsafe extern "C" fn unmake(_: *const clap_plugin) {
    say("editor destroyed");
}
unsafe extern "C" fn parent(plugin: *const clap_plugin, _: *const clap_window) -> bool {
    match inner(plugin).opening {
        order::CRASH_OPENING => crash(),
        order::HANG_OPENING => hang(),
        _ => {}
    }
    true
}
unsafe extern "C" fn no(_: *const clap_plugin) -> bool {
    false
}

static ENTRY: clap_plugin_entry = clap_plugin_entry {
    clap_version: CLAP_VERSION,
    init: Some(loaded),
    deinit: Some(unloaded),
    get_factory: Some(factory),
};
unsafe extern "C" fn loaded(_: *const c_char) -> bool {
    true
}
unsafe extern "C" fn unloaded() {}
unsafe extern "C" fn factory(id: *const c_char) -> *const c_void {
    if CStr::from_ptr(id) == CLAP_PLUGIN_FACTORY_ID {
        return (&raw const FACTORY).cast();
    }
    null()
}

fn made() -> Instantiated {
    made_as(PluginKind::Effect)
}

pub(crate) fn made_as(kind: PluginKind) -> Instantiated {
    // SAFETY: the statics above, which are all it has.
    let entry = unsafe { PluginEntry::load_from_raw(&ENTRY, c"/a/stand-in.clap") }.unwrap();
    let (bundle, id) = (Path::new("/a/stand-in.clap"), ID.to_str().unwrap());
    instantiate_entry(entry, bundle, id, "Stand-in", kind, 48_000.0, 256).unwrap()
}

#[test]
fn a_clap_plugin_is_stopped_by_the_engine_and_destroyed_by_the_thread_that_made_it() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    said();
    let (mut one, _another) = (made(), made());
    let (mut l, mut r) = ([0.0; 64], [0.0; 64]);
    one.plugin.process(&mut l, &mut r, &[]);

    drop(one.handle);
    settle();
    assert_eq!(said(), [], "the engine still plays it");

    let plugin = one.plugin;
    let engine = std::thread::spawn(|| drop(plugin));
    let there = engine.thread().id();
    engine.join().unwrap();
    settle();
    let here = std::thread::current().id();
    let want = [
        ("stopped", there),
        ("deactivated", here),
        ("destroyed", here),
    ];
    assert_eq!(said(), want);
}

#[test]
fn an_editor_that_says_it_was_not_shown_is_open_all_the_same() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    said();
    let mut it = made();
    let Some(crate::PluginHandle::Clap(handle)) = &mut it.handle else {
        panic!("it has a handle");
    };
    let plan = handle.plan_gui().unwrap();
    // SAFETY: the stand-in does nothing with the window.
    unsafe { handle.open_gui_embedded(plan, 1, None) }.unwrap();
    assert!(handle.gui_visible());

    // Put away and brought back, it is still the same one.
    assert!(handle.hide_gui());
    assert!(handle.show_gui());
    let what: Vec<&str> = said().into_iter().map(|(what, _)| what).collect();
    assert_eq!(what, ["editor made"]);
}

/// Its second output by whoever asks for it, here or in a process of its own.
#[cfg(test)]
pub(crate) fn has_its_kit_apart(kit: &mut dyn Plugin) {
    let outs = kit.outs();
    assert_eq!(outs.iter().map(|o| (o.id, o.name.as_str())).collect::<Vec<_>>(), [(1, "Kit")]);
    let note = NoteEvent::On { frame: 0, pitch: 60, velocity: 0.5, channel: 0 };
    let (mut l, mut r) = ([0.0; 64], [0.0; 64]);
    let mut to = vec![[(); 2].map(|_| vec![0.0; 64]); 2];
    // One that it does not have stays silent.
    let mut outs = Outs::new(&[9, 1], &mut to);
    kit.process_outs(&mut l, &mut r, &[note], &mut outs);
    assert_eq!((l[63], r[63]), (0.1, 0.1));
    assert_eq!([to[0][0][63], to[0][1][63], to[1][0][63], to[1][1][63]], [0.0, 0.0, 1.0, 2.0]);
}

#[test]
fn what_is_in_another_output_is_had_by_whoever_asks_for_it_and_not_in_the_first() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    has_its_kit_apart(&mut *made_as(PluginKind::Instrument).plugin);
    assert!(made().plugin.outs().is_empty(), "an effect has nothing to be had apart");
}
