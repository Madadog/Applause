//! **Messages between a VST3 component and its controller.**
//!
//! A plugin split in two talks to itself through `IConnectionPoint`: the host
//! introduces the halves and they `notify` each other. It is how many of them
//! feed a spectrum or a scope, whose data is no parameter. The format has both
//! halves do this on the main thread, and an editor takes it that way — it is
//! free to draw from inside `notify`. Not every component keeps to it: some
//! send from the middle of `process`.
//!
//! So the halves are not given to each other but to a [`Proxy`], which is what
//! other hosts do too. A message sent on the main thread goes straight through,
//! because a plugin may look for its effect on the next line. One sent on any
//! other waits in the [`Post`] for the next pump.
//!
//! The message itself is ours ([`HostMessage`], made when a plugin asks the
//! host for one), and a sender may keep one and refill it for every block. A
//! waiting message is therefore told that it is being waited on
//! ([`HELD`]), and keeps what it has handed out alive until it is not.

// The COM trait impls keep the VST3 SDK's camelCase parameter names.
#![allow(non_snake_case)]

use std::collections::HashMap;
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use vst3::Steinberg::Vst::IAttributeList_::AttrID;
use vst3::Steinberg::Vst::{
    IAttributeList, IAttributeListTrait, IConnectionPoint, IConnectionPointTrait, IMessage,
    IMessageTrait,
};
use vst3::Steinberg::{
    char16, int64, kInvalidArgument, kResultFalse, kResultOk, tresult, uint32, FIDString,
};
use vst3::{Class, ComPtr, ComRef, ComWrapper};

/// How many messages wait for one pump. Enough for a block's worth a frame
/// from several senders; past it they are refused, which a sender can see.
const POST_CAPACITY: usize = 64;

/// An attribute only this host sets, on a message it is holding: 1 to hold, 0
/// to let go. An attribute because that is the one way to reach a message that
/// may be somebody else's class; theirs will store it and take no notice.
const HELD: &CStr = c"applause.held";

/// Messages for the main thread, from any other.
pub(crate) struct Post {
    /// The thread that pumps.
    main: AtomicU64,
    waiting: Mutex<Vec<Letter>>,
    /// The other half of a pair that is swapped, so taking what is waiting
    /// holds the lock for no longer than that.
    opened: Mutex<Vec<Letter>>,
}

struct Letter {
    to: ComPtr<IConnectionPoint>,
    message: ComPtr<IMessage>,
}

fn this_thread() -> u64 {
    // SAFETY: no preconditions. Not `thread::current`, which allocates the
    // first time a thread that Rust did not start asks.
    unsafe { libc::pthread_self() as u64 }
}

impl Post {
    /// Made on the main thread.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            main: AtomicU64::new(this_thread()),
            waiting: Mutex::new(Vec::with_capacity(POST_CAPACITY)),
            opened: Mutex::new(Vec::with_capacity(POST_CAPACITY)),
        })
    }

    /// Hand over everything that is waiting. Main thread, every frame, editor
    /// or no editor: what arrives may be state the controller has to have.
    pub fn deliver(&self) {
        self.main.store(this_thread(), Ordering::Relaxed);
        let mut opened = self.opened.lock().unwrap();
        std::mem::swap(&mut *self.waiting.lock().unwrap(), &mut *opened);
        for letter in opened.drain(..) {
            // SAFETY: both references are counted and ours.
            unsafe {
                let _ = letter.to.notify(letter.message.as_ptr());
                hold(&letter.message, false);
            }
        }
    }

    fn post(&self, to: &ComPtr<IConnectionPoint>, message: ComPtr<IMessage>) -> tresult {
        // The main thread has this lock for one swap. The sender may be the
        // audio thread, so it looks again a few times and never waits.
        for _ in 0..64 {
            let Ok(mut waiting) = self.waiting.try_lock() else {
                std::hint::spin_loop();
                continue;
            };
            if waiting.len() == waiting.capacity() {
                break;
            }
            // SAFETY: a live message, on the thread that is sending it.
            unsafe { hold(&message, true) };
            waiting.push(Letter {
                to: to.clone(),
                message,
            });
            return kResultOk;
        }
        kResultFalse
    }
}

unsafe fn hold(message: &ComPtr<IMessage>, on: bool) {
    if let Some(attributes) = ComRef::from_raw(message.getAttributes()) {
        let _ = attributes.setInt(HELD.as_ptr(), on as int64);
    }
}

/// Stands in for one half of a plugin, in front of the other.
struct Proxy {
    to: ComPtr<IConnectionPoint>,
    post: Arc<Post>,
}

impl Class for Proxy {
    type Interfaces = (IConnectionPoint,);
}

impl IConnectionPointTrait for Proxy {
    unsafe fn connect(&self, _other: *mut IConnectionPoint) -> tresult {
        // Already is, and the plugin does not get to choose to what.
        kResultFalse
    }
    unsafe fn disconnect(&self, _other: *mut IConnectionPoint) -> tresult {
        kResultOk
    }
    unsafe fn notify(&self, message: *mut IMessage) -> tresult {
        let Some(letter) = ComRef::from_raw(message) else {
            return kInvalidArgument;
        };
        if self.post.main.load(Ordering::Relaxed) == this_thread() {
            return self.to.notify(message);
        }
        self.post.post(&self.to, letter.to_com_ptr())
    }
}

/// Two halves that have been introduced: each, and its stand-in for the other.
#[derive(Default)]
pub(crate) struct Link(Vec<(ComPtr<IConnectionPoint>, ComPtr<IConnectionPoint>)>);

impl Link {
    /// Part them. Each holds the other until then, so neither would ever go.
    pub unsafe fn cut(&mut self) {
        for (half, proxy) in self.0.drain(..) {
            let _ = half.disconnect(proxy.as_ptr());
        }
    }
}

/// Introduce two halves to each other. Each keeps the stand-in it is given,
/// and with it the other half, until the link is [cut](Link::cut).
pub(crate) unsafe fn connect(
    one: &ComPtr<IConnectionPoint>,
    other: &ComPtr<IConnectionPoint>,
    post: &Arc<Post>,
) -> Link {
    let mut link = Link::default();
    for (half, to) in [(one, other), (other, one)] {
        let proxy = ComWrapper::new(Proxy {
            to: to.clone(),
            post: Arc::clone(post),
        });
        if let Some(proxy) = proxy.to_com_ptr::<IConnectionPoint>() {
            if half.connect(proxy.as_ptr()) == kResultOk {
                link.0.push((half.clone(), proxy));
            }
        }
    }
    link
}

// ---------------------------------------------------------------------------
// the message
// ---------------------------------------------------------------------------

/// `IAttributeList` backing store for host-created `IMessage`s (the channel a
/// split component/controller pair talks through).
#[derive(Default)]
pub(crate) struct HostAttributes {
    values: Mutex<HashMap<Vec<u8>, AttrValue>>,
    /// How many times over this is waiting in a [`Post`], and what was
    /// replaced meanwhile: whoever is reading the message on the main thread
    /// may have a pointer into it.
    held: Mutex<(u32, Vec<AttrValue>)>,
}

enum AttrValue {
    Int(i64),
    Float(f64),
    Str(Vec<char16>),
    Bin(Vec<u8>),
}

impl HostAttributes {
    fn key(id: AttrID) -> Vec<u8> {
        if id.is_null() {
            return Vec::new();
        }
        unsafe { CStr::from_ptr(id).to_bytes().to_vec() }
    }

    fn put(&self, id: AttrID, value: AttrValue) {
        let old = self.values.lock().unwrap().insert(Self::key(id), value);
        let mut held = self.held.lock().unwrap();
        if let (Some(old), true) = (old, held.0 > 0) {
            held.1.push(old);
        }
    }

    fn hold(&self, on: bool) {
        let mut held = self.held.lock().unwrap();
        held.0 = match on {
            true => held.0 + 1,
            false => held.0.saturating_sub(1),
        };
        if held.0 == 0 {
            held.1.clear();
        }
    }
}

impl Class for HostAttributes {
    type Interfaces = (IAttributeList,);
}

impl IAttributeListTrait for HostAttributes {
    unsafe fn setInt(&self, id: AttrID, value: int64) -> tresult {
        if !id.is_null() && CStr::from_ptr(id) == HELD {
            self.hold(value != 0);
            return kResultOk;
        }
        self.put(id, AttrValue::Int(value));
        kResultOk
    }
    unsafe fn getInt(&self, id: AttrID, value: *mut int64) -> tresult {
        match self.values.lock().unwrap().get(&Self::key(id)) {
            Some(AttrValue::Int(v)) => {
                *value = *v;
                kResultOk
            }
            _ => kResultFalse,
        }
    }
    unsafe fn setFloat(&self, id: AttrID, value: f64) -> tresult {
        self.put(id, AttrValue::Float(value));
        kResultOk
    }
    unsafe fn getFloat(&self, id: AttrID, value: *mut f64) -> tresult {
        match self.values.lock().unwrap().get(&Self::key(id)) {
            Some(AttrValue::Float(v)) => {
                *value = *v;
                kResultOk
            }
            _ => kResultFalse,
        }
    }
    unsafe fn setString(&self, id: AttrID, string: *const char16) -> tresult {
        let mut v = Vec::new();
        if !string.is_null() {
            let mut p = string;
            while *p != 0 {
                v.push(*p);
                p = p.add(1);
            }
        }
        v.push(0);
        self.put(id, AttrValue::Str(v));
        kResultOk
    }
    unsafe fn getString(&self, id: AttrID, string: *mut char16, sizeInBytes: uint32) -> tresult {
        match self.values.lock().unwrap().get(&Self::key(id)) {
            Some(AttrValue::Str(v)) => {
                let cap = (sizeInBytes as usize / 2).min(v.len());
                for (i, &c) in v.iter().take(cap).enumerate() {
                    *string.add(i) = c;
                }
                if cap > 0 {
                    *string.add(cap - 1) = 0;
                }
                kResultOk
            }
            _ => kResultFalse,
        }
    }
    unsafe fn setBinary(&self, id: AttrID, data: *const c_void, sizeInBytes: uint32) -> tresult {
        let bytes = if data.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(data as *const u8, sizeInBytes as usize).to_vec()
        };
        self.put(id, AttrValue::Bin(bytes));
        kResultOk
    }
    unsafe fn getBinary(
        &self,
        id: AttrID,
        data: *mut *const c_void,
        sizeInBytes: *mut uint32,
    ) -> tresult {
        // Returns a pointer into the stored value — valid until the key is
        // overwritten, which matches how the reference HostAttributeList behaves.
        match self.values.lock().unwrap().get(&Self::key(id)) {
            Some(AttrValue::Bin(v)) => {
                *data = v.as_ptr() as *const c_void;
                *sizeInBytes = v.len() as uint32;
                kResultOk
            }
            _ => kResultFalse,
        }
    }
}

/// Host-created `IMessage` (returned from `IHostApplication::createInstance`).
pub(crate) struct HostMessage {
    /// Every id it has been given, NUL-terminated, and which is current. Kept,
    /// because `getMessageID` hands out a pointer; a message that is reused is
    /// given the same one or two over and over.
    ids: Mutex<(Vec<Box<[u8]>>, usize)>,
    attrs: ComWrapper<HostAttributes>,
}

impl HostMessage {
    pub fn new() -> Self {
        Self {
            ids: Mutex::new((vec![Box::new([0])], 0)),
            attrs: ComWrapper::new(HostAttributes::default()),
        }
    }
}

impl Class for HostMessage {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for HostMessage {
    unsafe fn getMessageID(&self) -> FIDString {
        let ids = self.ids.lock().unwrap();
        ids.0[ids.1].as_ptr() as FIDString
    }
    unsafe fn setMessageID(&self, id: FIDString) {
        let id = match id.is_null() {
            true => c"",
            false => CStr::from_ptr(id),
        }
        .to_bytes_with_nul();
        let mut ids = self.ids.lock().unwrap();
        ids.1 = match ids.0.iter().position(|had| **had == *id) {
            Some(at) => at,
            None => {
                ids.0.push(id.into());
                ids.0.len() - 1
            }
        };
    }
    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        self.attrs
            .as_com_ref::<IAttributeList>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::ThreadId;

    /// A controller that notes what it is told, and on which thread.
    #[derive(Default)]
    struct Controller {
        heard: Mutex<Vec<(String, Vec<u8>, ThreadId)>>,
        peer: Mutex<Option<ComPtr<IConnectionPoint>>>,
    }

    impl Class for Controller {
        type Interfaces = (IConnectionPoint,);
    }

    impl IConnectionPointTrait for Controller {
        unsafe fn connect(&self, other: *mut IConnectionPoint) -> tresult {
            *self.peer.lock().unwrap() = ComRef::from_raw(other).map(|r| r.to_com_ptr());
            kResultOk
        }
        unsafe fn disconnect(&self, _: *mut IConnectionPoint) -> tresult {
            kResultOk
        }
        unsafe fn notify(&self, message: *mut IMessage) -> tresult {
            let message = ComRef::from_raw(message).unwrap();
            let id = CStr::from_ptr(message.getMessageID());
            let attributes = ComRef::from_raw(message.getAttributes()).unwrap();
            let (mut data, mut size) = (std::ptr::null(), 0);
            attributes.getBinary(c"data".as_ptr(), &mut data, &mut size);
            let data = std::slice::from_raw_parts(data as *const u8, size as usize);
            self.heard.lock().unwrap().push((
                id.to_str().unwrap().to_owned(),
                data.to_vec(),
                std::thread::current().id(),
            ));
            kResultOk
        }
    }

    unsafe fn fill(message: &ComPtr<IMessage>, data: &[u8]) {
        message.setMessageID(c"spectrum".as_ptr());
        let attributes = ComRef::from_raw(message.getAttributes()).unwrap();
        let bytes = data.as_ptr() as *const c_void;
        attributes.setBinary(c"data".as_ptr(), bytes, data.len() as u32);
    }

    /// Two halves, introduced; the one to look at, and the stand-in for it
    /// that the other one sends to.
    fn pair(post: &Arc<Post>) -> (ComWrapper<Controller>, ComPtr<IConnectionPoint>) {
        let (component, controller) = (
            ComWrapper::new(Controller::default()),
            ComWrapper::new(Controller::default()),
        );
        unsafe {
            connect(
                &component.to_com_ptr().unwrap(),
                &controller.to_com_ptr().unwrap(),
                post,
            )
        };
        let sends_to = component.peer.lock().unwrap().clone().unwrap();
        (controller, sends_to)
    }

    fn message() -> ComPtr<IMessage> {
        ComWrapper::new(HostMessage::new()).to_com_ptr().unwrap()
    }

    #[test]
    fn a_message_sent_on_the_main_thread_has_arrived_when_notify_returns() {
        let post = Post::new();
        let (controller, sends_to) = pair(&post);
        let m = message();
        unsafe {
            fill(&m, b"now");
            assert_eq!(sends_to.notify(m.as_ptr()), kResultOk);
        }
        let heard = controller.heard.lock().unwrap();
        assert_eq!(heard[0].0, "spectrum");
        assert_eq!(heard[0].1, b"now");
    }

    #[test]
    fn a_message_sent_while_processing_is_delivered_on_the_main_thread() {
        let post = Post::new();
        let (controller, sends_to) = pair(&post);
        std::thread::spawn(move || unsafe {
            // One message, refilled for every block, as a careful sender does
            // to save asking for another.
            let m = message();
            for block in 0..POST_CAPACITY as u8 {
                fill(&m, &[block; 1000]);
                assert_eq!(sends_to.notify(m.as_ptr()), kResultOk);
            }
            assert_eq!(sends_to.notify(m.as_ptr()), kResultFalse, "full");
        })
        .join()
        .unwrap();
        assert!(controller.heard.lock().unwrap().is_empty(), "not yet");

        post.deliver();
        let heard = controller.heard.lock().unwrap();
        assert_eq!(heard.len(), POST_CAPACITY);
        let here = std::thread::current().id();
        for (_, data, on) in heard.iter() {
            assert_eq!(*on, here);
            assert_eq!(data.len(), 1000);
        }
    }

    #[test]
    fn what_a_waiting_message_handed_out_outlives_its_replacement() {
        let m = message();
        unsafe {
            fill(&m, &[1; 64]);
            hold(&m, true);
            let attributes = ComRef::from_raw(m.getAttributes()).unwrap();
            let (mut data, mut size) = (std::ptr::null(), 0);
            attributes.getBinary(c"data".as_ptr(), &mut data, &mut size);
            for n in 2..10 {
                fill(&m, &[n; 64]);
            }
            let read = std::slice::from_raw_parts(data as *const u8, size as usize);
            assert_eq!(read, [1; 64]);
            hold(&m, false);
        }
    }
}
