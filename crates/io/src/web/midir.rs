//! What `midi.rs` uses of `midir`, by its names, on Web MIDI.
//!
//! A browser asks before it lets a page have any port, and answers later: the
//! first list of them is empty, and one read after the answer is not.

use std::ffi::{c_char, c_void, CString};
use std::sync::{Arc, Mutex};

extern "C" {
    /// The names, a line each, into `to`. Returns how long they are.
    fn applause_midi_ports(to: *mut u8, room: usize) -> usize;
    /// `heard` is called on the page's own thread, with the time in
    /// microseconds and up to three bytes in one number.
    fn applause_midi_open(
        name: *const c_char,
        heard: extern "C" fn(*const c_void, f64, u32, u32),
        with: *const c_void,
    ) -> u32;
    fn applause_midi_close(port: u32);
}

pub enum Ignore {
    None,
}

pub struct MidiInput(());

#[derive(Clone)]
pub struct Port(String);

impl MidiInput {
    pub fn new(_: &str) -> Result<Self, String> {
        Ok(Self(()))
    }

    pub fn ignore(&mut self, _: Ignore) {}

    pub fn ports(&self) -> Vec<Port> {
        let mut text = vec![0u8; 8192];
        // SAFETY: writes no more than it is told there is room for.
        let long = unsafe { applause_midi_ports(text.as_mut_ptr(), text.len()) };
        text.truncate(long);
        let text = String::from_utf8_lossy(&text);
        text.lines().map(|name| Port(name.to_string())).collect()
    }

    pub fn port_name(&self, port: &Port) -> Result<String, String> {
        Ok(port.0.clone())
    }

    pub fn connect<T: Send + 'static>(
        self,
        port: &Port,
        _: &str,
        heard: impl FnMut(u64, &[u8], &mut T) + Send + 'static,
        with: T,
    ) -> Result<MidiInputConnection<T>, String> {
        let (mut heard, mut with) = (heard, with);
        let call: Call = Mutex::new(Some(Box::new(move |at, bytes: &[u8]| {
            heard(at, bytes, &mut with)
        })));
        let call = Arc::new(call);
        let name = CString::new(port.0.as_str()).map_err(|e| e.to_string())?;
        // Never given back: a message may be on its way as the port is closed.
        // What it would have called is, though.
        let raw = Arc::into_raw(Arc::clone(&call)).cast();
        // SAFETY: `raw` is what `message` takes it for, for good.
        let port = unsafe { applause_midi_open(name.as_ptr(), message, raw) };
        match port {
            0 => Err("it is gone".into()),
            port => Ok(MidiInputConnection {
                port,
                call,
                _with: std::marker::PhantomData,
            }),
        }
    }
}

type Call = Mutex<Option<Box<dyn FnMut(u64, &[u8]) + Send>>>;

extern "C" fn message(call: *const c_void, at: f64, bytes: u32, long: u32) {
    // SAFETY: what `connect` gave it, which is never given back.
    let call = unsafe { &*call.cast::<Call>() };
    if let Some(call) = call.lock().ok().as_mut().and_then(|c| c.as_mut()) {
        call(at as u64, &bytes.to_le_bytes()[..long.min(3) as usize]);
    }
}

pub struct MidiInputConnection<T> {
    port: u32,
    call: Arc<Call>,
    _with: std::marker::PhantomData<T>,
}

impl<T> Drop for MidiInputConnection<T> {
    fn drop(&mut self) {
        // SAFETY: the number `devices.js` gave it.
        unsafe { applause_midi_close(self.port) };
        if let Ok(mut call) = self.call.lock() {
            *call = None;
        }
    }
}
