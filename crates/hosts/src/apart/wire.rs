//! **The slow connection**: everything that is not a block of sound. An ordinary
//! local socket, and messages written out byte by byte.
//!
//! A message is how long it is, which question it belongs to (0 for what nobody
//! asked), which plugin it is about, what kind it is, and then its own contents.
//! Numbers are sent as their bits, so that a parameter comes out of the other end
//! as the number that went in.
//!
//! Neither end may hang on the other. The plugin's process never waits to send:
//! what does not go at once is kept ([`Wire::flush`]). Ours waits for an answer,
//! with a limit ([`super::process`]).

use std::io::ErrorKind;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use applause_plugin::{ParamInfo, PluginRef};

/// The longest message there is any sense in: a sampler that keeps its samples
/// in its state sends a few hundred megabytes.
const LONGEST: usize = 1 << 30;

/// Length, question, plugin, kind.
const HEAD: usize = 13;

/// What can be said. From us, and then from the plugin's process.
pub(crate) mod say {
    pub const MAKE: u8 = 1;
    pub const LET_GO: u8 = 2;
    pub const LOAD: u8 = 3;
    pub const SAVE: u8 = 4;
    pub const NOTE_NAMES: u8 = 5;
    pub const PARAM_LIST: u8 = 6;
    pub const READ_PARAMS: u8 = 7;
    pub const PUSH_PARAM: u8 = 8;
    pub const GUI_HOME: u8 = 9;
    pub const GUI_OPEN: u8 = 10;
    pub const GUI_HIDE: u8 = 11;
    pub const GUI_CLOSE: u8 = 12;

    pub const HELLO: u8 = 64;
    pub const ANSWER: u8 = 65;
    pub const TICK: u8 = 66;
    pub const STATE: u8 = 67;
}

pub(crate) struct Message {
    pub question: u32,
    pub plugin: u32,
    pub kind: u8,
    pub body: Vec<u8>,
}

/// One end of the socket, and what has been read and not written of messages.
pub(crate) struct Wire {
    socket: UnixStream,
    coming: Vec<u8>,
    going: Vec<u8>,
    /// How much of `going` has gone.
    gone: usize,
    /// Descriptors that came with what has been read, in order.
    handed: std::collections::VecDeque<OwnedFd>,
}

impl Wire {
    pub fn new(socket: UnixStream) -> std::io::Result<Wire> {
        socket.set_nonblocking(true)?;
        Ok(Wire {
            socket,
            coming: Vec::new(),
            going: Vec::new(),
            gone: 0,
            handed: Default::default(),
        })
    }

    pub fn socket(&self) -> &UnixStream {
        &self.socket
    }

    /// Put a message in line to go. [`flush`](Self::flush) sends it.
    pub fn say(&mut self, question: u32, plugin: u32, kind: u8, body: &[u8]) {
        let long = (HEAD - 4 + body.len()) as u32;
        self.going.extend(long.to_le_bytes());
        self.going.extend(question.to_le_bytes());
        self.going.extend(plugin.to_le_bytes());
        self.going.push(kind);
        self.going.extend(body);
    }

    /// Send what will go without waiting. Whether all of it has.
    pub fn flush(&mut self) -> std::io::Result<bool> {
        self.send(None)
    }

    /// The same, with a descriptor beside the first byte.
    pub fn flush_with(&mut self, fd: BorrowedFd) -> std::io::Result<bool> {
        self.send(Some(fd))
    }

    fn send(&mut self, mut fd: Option<BorrowedFd>) -> std::io::Result<bool> {
        while self.gone < self.going.len() {
            match send(&self.socket, &self.going[self.gone..], fd) {
                Ok(n) => {
                    self.gone += n;
                    fd = None;
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(false),
                Err(e) => return Err(e),
            }
        }
        self.going.clear();
        self.gone = 0;
        Ok(true)
    }

    /// Read what there is, without waiting. `false` at the end: the other side
    /// has gone.
    pub fn read(&mut self) -> std::io::Result<bool> {
        let mut some = [0u8; 64 * 1024];
        loop {
            match receive(&self.socket, &mut some, &mut self.handed) {
                Ok(0) => return Ok(false),
                Ok(n) => {
                    self.coming.extend_from_slice(&some[..n]);
                    if n < some.len() {
                        return Ok(true);
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(true),
                Err(e) if e.kind() == ErrorKind::ConnectionReset => return Ok(false),
                Err(e) => return Err(e),
            }
        }
    }

    /// The next whole message of what has been read. An error is a length that
    /// cannot be one, after which nothing can be made of the rest.
    pub fn next(&mut self) -> Result<Option<Message>, String> {
        let number = |at: usize| {
            let four = self.coming.get(at..at + 4)?;
            Some(u32::from_le_bytes(four.try_into().ok()?))
        };
        let Some(long) = number(0).map(|n| n as usize) else {
            return Ok(None);
        };
        if !(HEAD - 4..LONGEST).contains(&long) {
            return Err("it said something that makes no sense".into());
        }
        if self.coming.len() < 4 + long {
            return Ok(None);
        }
        let it = Message {
            question: number(4).unwrap_or(0),
            plugin: number(8).unwrap_or(0),
            kind: self.coming[12],
            body: self.coming[HEAD..4 + long].to_vec(),
        };
        self.coming.drain(..4 + long);
        Ok(Some(it))
    }

    /// The oldest descriptor that has come and not been taken.
    pub fn take_fd(&mut self) -> Option<OwnedFd> {
        self.handed.pop_front()
    }

    /// Wait until there is something to read, or room for what is to go, for
    /// `ms` at the longest.
    pub fn wait(&self, ms: i32) {
        let mut on = libc::pollfd {
            fd: self.socket.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        if self.gone < self.going.len() {
            on.events |= libc::POLLOUT;
        }
        // SAFETY: one descriptor, live as long as `self`.
        unsafe { libc::poll(&mut on, 1, ms) };
    }
}

/// Room for one descriptor beside a message, aligned as its header wants.
#[repr(C, align(8))]
struct Beside([u8; 32]);

fn send(socket: &UnixStream, bytes: &[u8], fd: Option<BorrowedFd>) -> std::io::Result<usize> {
    let mut part = libc::iovec {
        iov_base: bytes.as_ptr().cast_mut().cast(),
        iov_len: bytes.len(),
    };
    let mut beside = Beside([0; 32]);
    // SAFETY: plain data for which zero is "none"; then filled with pointers to
    // the two locals above, which outlive the call, and the one header the
    // macros say there is room for.
    let sent = unsafe {
        let mut message: libc::msghdr = std::mem::zeroed();
        message.msg_iov = &mut part;
        message.msg_iovlen = 1;
        if let Some(fd) = fd {
            let size = std::mem::size_of::<libc::c_int>() as u32;
            message.msg_control = beside.0.as_mut_ptr().cast();
            message.msg_controllen = libc::CMSG_SPACE(size) as _;
            let head = libc::CMSG_FIRSTHDR(&message);
            (*head).cmsg_level = libc::SOL_SOCKET;
            (*head).cmsg_type = libc::SCM_RIGHTS;
            (*head).cmsg_len = libc::CMSG_LEN(size) as _;
            let at = libc::CMSG_DATA(head).cast::<libc::c_int>();
            at.write_unaligned(fd.as_raw_fd());
        }
        let flags = libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT;
        libc::sendmsg(socket.as_raw_fd(), &message, flags)
    };
    usize::try_from(sent).map_err(|_| std::io::Error::last_os_error())
}

fn receive(
    socket: &UnixStream,
    into: &mut [u8],
    handed: &mut std::collections::VecDeque<OwnedFd>,
) -> std::io::Result<usize> {
    let mut part = libc::iovec {
        iov_base: into.as_mut_ptr().cast(),
        iov_len: into.len(),
    };
    let mut beside = Beside([0; 32]);
    // SAFETY: as in `send`. The descriptors read out of the headers are new, and
    // ours to close.
    unsafe {
        let mut message: libc::msghdr = std::mem::zeroed();
        message.msg_iov = &mut part;
        message.msg_iovlen = 1;
        message.msg_control = beside.0.as_mut_ptr().cast();
        message.msg_controllen = beside.0.len() as _;
        let flags = libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC;
        let got = libc::recvmsg(socket.as_raw_fd(), &mut message, flags);
        let got = usize::try_from(got).map_err(|_| std::io::Error::last_os_error())?;
        let mut head = libc::CMSG_FIRSTHDR(&message);
        while !head.is_null() {
            if (*head).cmsg_level == libc::SOL_SOCKET && (*head).cmsg_type == libc::SCM_RIGHTS {
                let at = libc::CMSG_DATA(head).cast::<libc::c_int>();
                handed.push_back(OwnedFd::from_raw_fd(at.read_unaligned()));
            }
            head = libc::CMSG_NXTHDR(&message, head);
        }
        Ok(got)
    }
}

// --- what is in a message -----------------------------------------------------

/// The contents of a message, being written.
#[derive(Default)]
pub(crate) struct Out(pub Vec<u8>);

impl Out {
    pub fn u32(&mut self, n: u32) -> &mut Self {
        self.0.extend(n.to_le_bytes());
        self
    }
    pub fn u64(&mut self, n: u64) -> &mut Self {
        self.0.extend(n.to_le_bytes());
        self
    }
    pub fn f32(&mut self, n: f32) -> &mut Self {
        self.u32(n.to_bits())
    }
    pub fn f64(&mut self, n: f64) -> &mut Self {
        self.u64(n.to_bits())
    }
    pub fn yes(&mut self, is: bool) -> &mut Self {
        self.0.push(is.into());
        self
    }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.u32(b.len() as u32).0.extend(b);
        self
    }
    pub fn text(&mut self, s: &str) -> &mut Self {
        self.bytes(s.as_bytes())
    }
    pub fn size(&mut self, size: Option<(u32, u32)>) -> &mut Self {
        let (w, h) = size.unwrap_or((0, 0));
        self.yes(size.is_some()).u32(w).u32(h)
    }
    /// What went well, with what came of it, or what went wrong.
    pub fn outcome<T>(&mut self, of: &Result<T, String>, well: impl FnOnce(&mut Self, &T)) {
        self.yes(of.is_ok());
        match of {
            Ok(it) => well(self, it),
            Err(why) => {
                self.text(why);
            }
        }
    }

    pub fn plugin(&mut self, plugin: &PluginRef) -> Result<&mut Self, String> {
        use std::os::unix::ffi::OsStrExt as _;
        let (kind, at, id) = match plugin {
            PluginRef::Clap { bundle, id } => (0, bundle.as_os_str().as_bytes(), id.as_str()),
            PluginRef::Vst3 { module, uid } => (1, module.as_os_str().as_bytes(), uid.as_str()),
            PluginRef::Lv2 { uri } => (2, [].as_slice(), uri.as_str()),
            _ => return Err("only a hosted plugin has a process of its own".into()),
        };
        Ok(self.u32(kind).bytes(at).text(id))
    }

    /// All of it but `choices` and what is said of them, which no hosted format
    /// has.
    pub fn params(&mut self, params: &[ParamInfo]) -> &mut Self {
        self.u32(params.len() as u32);
        for p in params {
            self.u32(p.id).text(&p.name);
            self.f32(p.min).f32(p.max).f32(p.value).f32(p.default);
            self.yes(p.stepped).yes(p.logarithmic);
            self.text(p.section.as_deref().unwrap_or(""));
        }
        self
    }
}

/// The contents of a message, being read. `None` is a message that ends before
/// it should.
pub(crate) struct In<'a>(pub &'a [u8]);

impl<'a> In<'a> {
    fn some(&mut self, n: usize) -> Option<&'a [u8]> {
        let (these, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(these)
    }
    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.some(4)?.try_into().ok()?))
    }
    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.some(8)?.try_into().ok()?))
    }
    pub fn f32(&mut self) -> Option<f32> {
        self.u32().map(f32::from_bits)
    }
    pub fn f64(&mut self) -> Option<f64> {
        self.u64().map(f64::from_bits)
    }
    pub fn yes(&mut self) -> Option<bool> {
        Some(self.some(1)?[0] != 0)
    }
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()?;
        self.some(n as usize)
    }
    pub fn text(&mut self) -> Option<String> {
        Some(String::from_utf8_lossy(self.bytes()?).into_owned())
    }
    pub fn size(&mut self) -> Option<Option<(u32, u32)>> {
        let is = self.yes()?;
        let size = (self.u32()?, self.u32()?);
        Some(is.then_some(size))
    }
    pub fn outcome<T>(
        &mut self,
        well: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<Result<T, String>> {
        match self.yes()? {
            true => well(self).map(Ok),
            false => self.text().map(Err),
        }
    }

    pub fn plugin(&mut self) -> Option<PluginRef> {
        use std::os::unix::ffi::OsStrExt as _;
        let kind = self.u32()?;
        let at = PathBuf::from(std::ffi::OsStr::from_bytes(self.bytes()?));
        let id = self.text()?;
        Some(match kind {
            0 => PluginRef::Clap { bundle: at, id },
            1 => PluginRef::Vst3 {
                module: at,
                uid: id,
            },
            2 => PluginRef::Lv2 { uri: id },
            _ => return None,
        })
    }

    pub fn params(&mut self) -> Option<Vec<ParamInfo>> {
        let n = self.u32()?;
        (0..n)
            .map(|_| {
                let (id, name) = (self.u32()?, self.text()?);
                let (min, max) = (self.f32()?, self.f32()?);
                let mut p = ParamInfo::new(id, name, min, max, self.f32()?);
                p.default = self.f32()?;
                p.stepped = self.yes()?;
                p.logarithmic = self.yes()?;
                p.section = Some(self.text()?).filter(|s| !s.is_empty());
                Some(p)
            })
            .collect()
    }
}
