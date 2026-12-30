//! **What an LV2 plugin keeps that is not a port.** A sampler's samples, a
//! table that was drawn: the `state` extension, as bytes a document can hold.
//!
//! The plugin hands over one value at a time, each under a key and of a type,
//! and is handed them back the same way. Keys and types are numbers that mean
//! something to this process only ([`crate::lv2_host::urid`]), so what is written
//! down are the URIs behind them; and so it is with the numbers inside the few
//! kinds of value that hold any. A value of a kind that may hold them where
//! nobody here would look is refused, which is the plugin's to know about.
//!
//! A path is written as the plugin gives it. It is not taken into the project's
//! package.
//!
//! **Threads.** A plugin may be asked for its state while it runs. It may be
//! given one only while it does not, unless it says otherwise, so it is given
//! before the engine has it; and [`restore`] is told whether that is still so.

use std::ffi::{c_char, c_void, CStr, CString};

use crate::lv2_host::{uri_of, urid};
use crate::lv2_lent::{Address, ExtensionData};

const INTERFACE: &CStr = c"http://lv2plug.in/ns/ext/state#interface";

/// Begins what is written, so that nothing else is taken for it.
const MAGIC: &[u8; 8] = b"LV2state";
const ATOM: &str = "http://lv2plug.in/ns/ext/atom#";

type Status = u32;
const SUCCESS: Status = 0;
const UNKNOWN: Status = 1;
const BAD_TYPE: Status = 2;
const BAD_FLAGS: Status = 3;
const NO_PROPERTY: Status = 5;

const IS_POD: u32 = 1;

type Store = unsafe extern "C" fn(*mut c_void, u32, *const c_void, usize, u32, u32) -> Status;
type Retrieve =
    unsafe extern "C" fn(*mut c_void, u32, *mut usize, *mut u32, *mut u32) -> *const c_void;

/// `LV2_State_Interface`.
#[repr(C)]
struct Interface {
    save: Option<
        unsafe extern "C" fn(*mut c_void, Store, *mut c_void, u32, *const *const Feature) -> Status,
    >,
    restore: Option<
        unsafe extern "C" fn(
            *mut c_void,
            Retrieve,
            *mut c_void,
            u32,
            *const *const Feature,
        ) -> Status,
    >,
}

/// `LV2_Feature`.
#[repr(C)]
struct Feature {
    uri: *const c_char,
    data: *mut c_void,
}

#[derive(Debug, PartialEq)]
struct Value {
    key: String,
    kind: String,
    flags: u32,
    bytes: Vec<u8>,
}

fn interface(at: &Address) -> Option<&Interface> {
    let ask: ExtensionData = at.extension_data?;
    // SAFETY: the plugin's own function, asked for the piece that has this name.
    // It is there for as long as the plugin's binary is.
    unsafe { ask(INTERFACE.as_ptr()).cast::<Interface>().as_ref() }
}

/// What the number `it` stands for.
fn named(it: u32) -> Option<String> {
    let uri = uri_of(it);
    // SAFETY: null, or text of the registry's, which is never let go of.
    let uri = (!uri.is_null()).then(|| unsafe { CStr::from_ptr(uri) })?;
    uri.to_str().ok().map(String::from)
}

fn number(uri: &str) -> Option<u32> {
    Some(urid(&CString::new(uri).ok()?))
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at + 4)?;
    Some(u32::from_ne_bytes(four.try_into().ok()?))
}

/// A value of the type `kind` with the number it holds, if it is of those that
/// hold one, as text; or `None` if it may have some that cannot be found.
fn to_text(kind: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    match kind.strip_prefix(ATOM) {
        Some("URID") => named(word(bytes, 0)?).map(String::into_bytes),
        // The size of an element and what it is, and then all of them.
        Some("Vector") => {
            let of = named(word(bytes, 4)?)?;
            let simple = ["Int", "Long", "Float", "Double", "Bool"];
            simple.contains(&of.strip_prefix(ATOM)?).then_some(())?;
            let mut out = bytes[..4].to_vec();
            out.extend((of.len() as u32).to_le_bytes());
            out.extend(of.as_bytes());
            out.extend(&bytes[8..]);
            Some(out)
        }
        Some("Object" | "Resource" | "Blank" | "Tuple" | "Sequence" | "Property" | "Literal") => {
            None
        }
        _ => Some(bytes.to_vec()),
    }
}

/// And back.
fn from_text(kind: &str, bytes: Vec<u8>) -> Option<Vec<u8>> {
    match kind.strip_prefix(ATOM) {
        Some("URID") => {
            let uri = String::from_utf8(bytes).ok()?;
            Some(number(&uri)?.to_ne_bytes().to_vec())
        }
        Some("Vector") => {
            let long = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
            let rest = bytes.get(8..)?;
            let of = std::str::from_utf8(rest.get(..long)?).ok()?;
            let mut out = bytes[..4].to_vec();
            out.extend(number(of)?.to_ne_bytes());
            out.extend(&rest[long..]);
            Some(out)
        }
        _ => Some(bytes),
    }
}

/// A panic must not get out into C.
fn guarded<R>(or: R, f: impl FnOnce() -> R) -> R {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(or)
}

unsafe extern "C" fn store(
    to: *mut c_void,
    key: u32,
    value: *const c_void,
    size: usize,
    kind: u32,
    flags: u32,
) -> Status {
    guarded(UNKNOWN, || {
        if flags & IS_POD == 0 {
            return BAD_FLAGS; // it points to something, and to what is not said
        }
        if value.is_null() && size > 0 {
            return UNKNOWN;
        }
        let bytes = match size {
            0 => &[][..],
            // SAFETY: as many bytes as the plugin says there are.
            _ => unsafe { std::slice::from_raw_parts(value.cast::<u8>(), size) },
        };
        let (Some(key), Some(kind)) = (named(key), named(kind)) else {
            return UNKNOWN;
        };
        let Some(bytes) = to_text(&kind, bytes) else {
            return BAD_TYPE;
        };
        // SAFETY: what `save` gave the plugin to give here.
        let all = unsafe { &mut *to.cast::<Vec<Value>>() };
        all.retain(|v| v.key != key);
        all.push(Value {
            key,
            kind,
            flags,
            bytes,
        });
        SUCCESS
    })
}

/// A value as it is given back: with this process's numbers, and where any kind
/// of number may be.
struct Ready {
    key: u32,
    kind: u32,
    flags: u32,
    size: usize,
    words: Vec<u64>,
}

impl Ready {
    fn of(v: Value) -> Option<Self> {
        let bytes = from_text(&v.kind, v.bytes)?;
        let mut words = vec![0u64; bytes.len().div_ceil(8).max(1)];
        for (word, eight) in words.iter_mut().zip(bytes.chunks(8)) {
            let mut b = [0; 8];
            b[..eight.len()].copy_from_slice(eight);
            *word = u64::from_ne_bytes(b);
        }
        Some(Self {
            key: number(&v.key)?,
            kind: number(&v.kind)?,
            flags: v.flags,
            size: bytes.len(),
            words,
        })
    }
}

unsafe extern "C" fn retrieve(
    from: *mut c_void,
    key: u32,
    size: *mut usize,
    kind: *mut u32,
    flags: *mut u32,
) -> *const c_void {
    // SAFETY: what `restore` gave the plugin to give here.
    let all = unsafe { &*from.cast::<Vec<Ready>>() };
    let found = all.iter().find(|v| v.key == key);
    let (s, k, f) = found.map_or((0, 0, 0), |v| (v.size, v.kind, v.flags));
    // SAFETY: each is somewhere to write to, or null.
    unsafe {
        if let Some(size) = size.as_mut() {
            *size = s;
        }
        if let Some(kind) = kind.as_mut() {
            *kind = k;
        }
        if let Some(flags) = flags.as_mut() {
            *flags = f;
        }
    }
    found.map_or(std::ptr::null(), |v| v.words.as_ptr().cast())
}

extern "C" {
    /// A plugin may let go of a path with `free`, so it has to be from there.
    fn strdup(text: *const c_char) -> *mut c_char;
    fn free(it: *mut c_void);
}

/// `LV2_State_Map_Path`: what a path is written as, and the way back. It is
/// written as it is.
#[repr(C)]
struct MapPath {
    handle: *mut c_void,
    abstract_path: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_char,
    absolute_path: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_char,
}

/// `LV2_State_Free_Path`.
#[repr(C)]
struct FreePath {
    handle: *mut c_void,
    free_path: unsafe extern "C" fn(*mut c_void, *mut c_char),
}

unsafe extern "C" fn same_path(_: *mut c_void, path: *const c_char) -> *mut c_char {
    match path.is_null() {
        true => std::ptr::null_mut(),
        // SAFETY: text, as the plugin gives it.
        false => unsafe { strdup(path) },
    }
}

unsafe extern "C" fn free_path(_: *mut c_void, path: *mut c_char) {
    // SAFETY: null, or one of `same_path`'s.
    unsafe { free(path.cast()) }
}

/// Do `f` with the features a plugin may want for this.
fn with_features<R>(f: impl FnOnce(*const *const Feature) -> R) -> R {
    let mut map = MapPath {
        handle: std::ptr::null_mut(),
        abstract_path: same_path,
        absolute_path: same_path,
    };
    let mut free = FreePath {
        handle: std::ptr::null_mut(),
        free_path,
    };
    let map = Feature {
        uri: c"http://lv2plug.in/ns/ext/state#mapPath".as_ptr(),
        data: (&raw mut map).cast(),
    };
    let free = Feature {
        uri: c"http://lv2plug.in/ns/ext/state#freePath".as_ptr(),
        data: (&raw mut free).cast(),
    };
    let all: [*const Feature; 3] = [&map, &free, std::ptr::null()];
    f(all.as_ptr())
}

/// What the plugin at `at`, which is there, wants kept. `None` if it keeps
/// nothing but its ports, or would not say.
pub(crate) fn save(at: Address) -> Option<Vec<u8>> {
    let save = interface(&at)?.save?;
    let mut all: Vec<Value> = Vec::new();
    // SAFETY: the plugin's own function, given its own handle; it calls back
    // before it returns or not at all.
    let status = with_features(|features| unsafe {
        save(at.handle, store, (&raw mut all).cast(), 0, features)
    });
    (status == SUCCESS && !all.is_empty()).then(|| written(&all))
}

/// Give the plugin at `at` what it wanted kept. Whether it took it. It must not
/// be running, unless it says that it can take one then.
pub(crate) fn restore(at: Address, state: &[u8]) -> bool {
    let restore = interface(&at).and_then(|i| i.restore);
    let (Some(restore), Some(all)) = (restore, read(state)) else {
        return false;
    };
    let mut all: Vec<Ready> = all.into_iter().filter_map(Ready::of).collect();
    // SAFETY: as in `save`.
    let status = with_features(|features| unsafe {
        restore(at.handle, retrieve, (&raw mut all).cast(), 0, features)
    });
    // One that asked for more than it had put away has the rest.
    matches!(status, SUCCESS | NO_PROPERTY)
}

fn written(all: &[Value]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let mut put = |bytes: &[u8]| {
        out.extend((bytes.len() as u64).to_le_bytes());
        out.extend(bytes);
    };
    for v in all {
        put(v.key.as_bytes());
        put(v.kind.as_bytes());
        put(&v.flags.to_le_bytes());
        put(&v.bytes);
    }
    out
}

fn read(state: &[u8]) -> Option<Vec<Value>> {
    let mut rest = state.strip_prefix(MAGIC)?;
    let mut all = Vec::new();
    while !rest.is_empty() {
        let mut next = || {
            let (long, after) = rest.split_at_checked(8)?;
            let long = u64::from_le_bytes(long.try_into().ok()?);
            let (it, after) = after.split_at_checked(usize::try_from(long).ok()?)?;
            rest = after;
            Some(it.to_vec())
        };
        all.push(Value {
            key: String::from_utf8(next()?).ok()?,
            kind: String::from_utf8(next()?).ok()?,
            flags: u32::from_le_bytes(next()?.try_into().ok()?),
            bytes: next()?,
        });
    }
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plugin that keeps a float, a path, a type and a list.
    #[derive(Default, Debug, PartialEq)]
    struct Keeps {
        level: f32,
        path: String,
        kind: String,
        list: Vec<f32>,
        refused: bool,
    }

    fn atom(name: &str) -> u32 {
        number(&format!("{ATOM}{name}")).unwrap()
    }

    fn key(name: &str) -> u32 {
        number(&format!("urn:keeps#{name}")).unwrap()
    }

    unsafe extern "C" fn keep(
        me: *mut c_void,
        store: Store,
        to: *mut c_void,
        _: u32,
        features: *const *const Feature,
    ) -> Status {
        unsafe {
            let me = &mut *me.cast::<Keeps>();
            let put = |k: &str, kind: &str, bytes: &[u8]| {
                let (at, long) = (bytes.as_ptr().cast(), bytes.len());
                store(to, key(k), at, long, atom(kind), IS_POD | 2)
            };
            put("level", "Float", &me.level.to_ne_bytes());
            let map = &*(**features).data.cast::<MapPath>();
            let path = CString::new(me.path.clone()).unwrap();
            let short = (map.abstract_path)(map.handle, path.as_ptr());
            put("path", "Path", CStr::from_ptr(short).to_bytes_with_nul());
            let freeing = &*(**features.add(1)).data.cast::<FreePath>();
            (freeing.free_path)(freeing.handle, short);
            put("kind", "URID", &number(&me.kind).unwrap().to_ne_bytes());
            let mut list = 4u32.to_ne_bytes().to_vec();
            list.extend(atom("Float").to_ne_bytes());
            list.extend(me.list.iter().flat_map(|x| x.to_ne_bytes()));
            put("list", "Vector", &list);
            me.refused = put("odd", "Object", &[0; 8]) == BAD_TYPE
                && store(to, key("p"), [0u8; 8].as_ptr().cast(), 8, atom("Int"), 0) == BAD_FLAGS;
        }
        SUCCESS
    }

    unsafe extern "C" fn take(
        me: *mut c_void,
        retrieve: Retrieve,
        from: *mut c_void,
        _: u32,
        _: *const *const Feature,
    ) -> Status {
        unsafe {
            let me = &mut *me.cast::<Keeps>();
            let get = |k: &str, kind: &str| {
                let (mut size, mut of, mut flags) = (0, 0, 0);
                let at = retrieve(from, key(k), &mut size, &mut of, &mut flags);
                assert!(!at.is_null() && at.cast::<u64>().is_aligned(), "{k}");
                assert_eq!((of, flags), (atom(kind), 3));
                std::slice::from_raw_parts(at.cast::<u8>(), size)
            };
            me.level = f32::from_bits(word(get("level", "Float"), 0).unwrap());
            let path = CStr::from_bytes_with_nul(get("path", "Path")).unwrap();
            me.path = path.to_str().unwrap().into();
            me.kind = named(word(get("kind", "URID"), 0).unwrap()).unwrap();
            let list = get("list", "Vector");
            assert_eq!(word(list, 4), Some(atom("Float")));
            let each = list[8..].chunks(4);
            me.list = each.map(|b| f32::from_bits(word(b, 0).unwrap())).collect();
            assert!(retrieve(
                from,
                key("odd"),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            )
            .is_null());
        }
        SUCCESS
    }

    unsafe extern "C" fn has(uri: *const c_char) -> *const c_void {
        static KEEPS: Interface = Interface {
            save: Some(keep),
            restore: Some(take),
        };
        match unsafe { CStr::from_ptr(uri) } == INTERFACE {
            true => (&raw const KEEPS).cast(),
            false => std::ptr::null(),
        }
    }

    #[test]
    fn what_a_plugin_keeps_comes_back_to_another_of_it() {
        let mut one = Keeps {
            level: 0.3,
            path: "/sounds/ä b.wav".into(),
            kind: "urn:some#kind".into(),
            list: vec![1.0, -2.0, 0.5],
            refused: false,
        };
        let at = |it: &mut Keeps| Address {
            handle: (&raw mut *it).cast(),
            extension_data: Some(has),
        };
        let state = save(at(&mut one)).unwrap();
        assert!(one.refused, "what could not be brought back was taken");
        let says = String::from_utf8_lossy(&state);
        assert!(says.contains("urn:some#kind"), "a number was written down");
        let mut two = Keeps::default();
        assert!(restore(at(&mut two), &state));
        one.refused = false;
        assert_eq!(two, one);
        // Something else, or a part of it.
        assert!(!restore(at(&mut two), b"CLAP"));
        assert!(!restore(at(&mut two), &state[..state.len() - 1]));
        assert_eq!(two, one);
        let none = Address {
            handle: std::ptr::null_mut(),
            extension_data: None,
        };
        assert_eq!(save(none), None);
    }

    /// A real sampler, given a recording to play, plays it, and so does another
    /// that is given what the first one keeps. Skipped where it is not
    /// installed (`samplv1-lv2`).
    #[test]
    fn a_real_sampler_has_its_recording_again() {
        use crate::{load_handle_state, save_handle_state};
        use applause_plugin::NoteEvent;
        const URI: &str = "http://samplv1.sourceforge.net/lv2";
        let _alone = crate::real_plugins::alone();
        // Its editor's library ends the program where there is no screen.
        std::env::set_var("QT_QPA_PLATFORM", "offscreen");
        let make = || crate::lv2_host::instantiate_lv2(URI, 48_000.0, 256);
        let (Ok(mut one), Ok(mut two)) = (make(), make()) else {
            eprintln!("samplv1 is not installed, skipping");
            return;
        };
        let peak = |plugin: &mut dyn applause_plugin::Plugin| {
            let notes = [NoteEvent::On {
                frame: 0,
                pitch: 60,
                velocity: 1.0,
                channel: 0,
            }];
            let mut peak = 0f32;
            for b in 0..60 {
                let (mut l, mut r) = ([0f32; 256], [0f32; 256]);
                plugin.process(&mut l, &mut r, if b == 40 { &notes } else { &[] });
                peak = l.iter().chain(&r).fold(peak, |a, x| a.max(x.abs()));
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            peak
        };
        assert_eq!(peak(&mut *make().unwrap().plugin), 0.0, "it has none");

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("tone.wav");
        let sound: Vec<u8> = (0..24_000)
            .map(|i| (f64::from(i) * 0.05).sin() * 20_000.0)
            .flat_map(|x| (x as i16).to_le_bytes())
            .collect();
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + sound.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend(48_000u32.to_le_bytes());
        wav.extend(96_000u32.to_le_bytes());
        wav.extend(b"\x02\0\x10\0data");
        wav.extend((sound.len() as u32).to_le_bytes());
        wav.extend(sound);
        std::fs::write(&path, wav).unwrap();
        let mut named = path.to_str().unwrap().as_bytes().to_vec();
        named.push(0);
        let state = written(&[Value {
            key: format!("{URI}#P101_SAMPLE_FILE"),
            kind: format!("{ATOM}Path"),
            flags: 3,
            bytes: named,
        }]);
        let first = one.handle.as_mut().unwrap();
        assert!(load_handle_state(first, &state));
        let kept = save_handle_state(first).expect("it has something to keep");
        assert!(load_handle_state(two.handle.as_mut().unwrap(), &kept));
        assert!(peak(&mut *two.plugin) > 0.01, "the other has it too");
        // It is running now, and does not say that it can take one.
        assert!(!load_handle_state(two.handle.as_mut().unwrap(), &kept));
        assert!(save_handle_state(two.handle.as_mut().unwrap()).is_some());
    }
}
