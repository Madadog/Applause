//! **Our side of the processes**: starting one for each plugin that is to have
//! one, asking it things, and finding out how it ended.
//!
//! There is one for each *product*, with every copy of it that one [`Keeper`] has
//! been asked for. They share what the plugin loads, a crash takes no other
//! plugin with it, and the rules of [`crate::ending`] hold in there as they do
//! here, because they are about copies of one library in one process. When the
//! last copy goes the process goes, all at once: what a plugin does as its
//! library is closed is where some crash, and nothing is left to do it for.
//!
//! # How it is started
//!
//! It is this program again, started with [`FLAG`](super::child::FLAG), like the
//! worker that scans for plugins and for the same reasons (`applause_scan`).
//! The socket is its standard input, which is the one descriptor that can be
//! given to a new process without copying this one first (`fork`): that would
//! mark all our memory as shared for a moment, and the audio thread would trip
//! over it page by page.
//!
//! # How it ends
//!
//! One thread for each process does nothing but wait for that. It knows why (a
//! crash, or that it was stopped for not answering), tells whoever is waiting for
//! a block, and takes the plugin's own helpers along.
//!
//! The other way round, when **we** end, the socket closes, however we end, and a
//! thread in the process that does nothing else ends it. See [`super::child`].

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use applause_plugin::{PluginKind, PluginRef};

use super::block::Map;
use super::child::{FLAG, VERSION};
use super::clock;
use super::handle::ApartHandle;
use super::near::{About, NearPlugin};
use super::wire::{say, In, Out, Wire};
use crate::{Instantiated, PluginHandle};

/// How long this program may take to say it is there, and a plugin to be made.
/// Generous: the disk may be cold, and a machine busy with something else.
const HELLO: Duration = Duration::from_secs(10);
const MAKE: Duration = Duration::from_secs(30);

/// How long a process has to leave by itself once it is told to.
const LEAVE: Duration = Duration::from_secs(1);

/// What to start for a plugin's process: this program, unless a test says
/// something else.
#[derive(Clone, Debug)]
pub struct Program {
    pub path: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
}

impl Default for Program {
    fn default() -> Self {
        Program {
            // Not `current_exe`, which is a path: this is the program that is
            // running, also when it has been built or installed again since.
            path: "/proc/self/exe".into(),
            args: vec![FLAG.into()],
            env: Vec::new(),
        }
    }
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Who has the processes. One for a session, or for several that share them.
#[derive(Default)]
pub struct Keeper {
    program: Program,
    running: Mutex<Vec<(PluginRef, Weak<Process>)>>,
    wake: Option<Wake>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Keeper {
    /// Another that starts the same program and wakes the same one, and has
    /// nothing running.
    pub fn like(&self) -> Self {
        Keeper {
            program: self.program.clone(),
            running: Mutex::default(),
            wake: self.wake.clone(),
        }
    }

    /// Start `program` instead of this one.
    pub fn with_program(mut self, program: Program) -> Self {
        self.program = program;
        self
    }

    /// Call `wake` when a process has ended that was not told to, from a thread
    /// of its own: for a frontend that draws nothing until something happens.
    pub fn with_wake(mut self, wake: impl Fn() + Send + Sync + 'static) -> Self {
        self.wake = Some(Arc::new(wake));
        self
    }

    /// Make `plugin` in its own process, starting that if it has none yet. `outs` as for
    /// [`crate::instantiate_plugin_ref`].
    pub fn make(
        &self,
        plugin: &PluginRef,
        sample_rate: f32,
        block: usize,
        outs: bool,
    ) -> Result<Instantiated, String> {
        let process = self.process_of(plugin)?;
        let (map, fd) = Map::new()?;
        let number = process.numbers.fetch_add(1, Ordering::Relaxed);
        let berth = Arc::new(Berth {
            map: Arc::new(map),
            number,
            lates: AtomicU32::new(0),
            process,
        });
        let process = &berth.process;
        held(&process.fate.berths).push((number, Arc::downgrade(&berth)));

        let mut body = Out::default();
        body.plugin(plugin)?.f32(sample_rate).u32(block as u32).yes(outs);
        let said = process.ask(
            number,
            say::MAKE,
            &body.0,
            Some(std::os::fd::AsFd::as_fd(&fd)),
            MAKE,
        );
        let said = said.inspect_err(|_| {
            // Stuck in there with nobody else to keep it for.
            if held(&process.fate.berths).len() == 1 {
                process.fate.stop();
            }
        })?;
        let about = In(&said).outcome(|said| {
            Some(About {
                kind: match said.yes()? {
                    true => PluginKind::Instrument,
                    false => PluginKind::Effect,
                },
                name: said.text()?,
                follows: said.yes()?,
                latency: said.u32()?,
                params: said.params()?,
                outs: {
                    let n = said.u32()?;
                    let out = |said: &mut In| Some(applause_plugin::Out { id: said.u32()? as u16, name: said.text()? });
                    (0..n).map(|_| out(said)).collect::<Option<_>>()?
                },
            })
        });
        let about = about.ok_or(NONSENSE)??;
        Ok(Instantiated {
            plugin: Box::new(NearPlugin::new(Arc::clone(&berth), about)),
            handle: Some(PluginHandle::Apart(ApartHandle::new(
                berth,
                matches!(plugin, PluginRef::Lv2 { .. }),
            ))),
        })
    }

    fn process_of(&self, plugin: &PluginRef) -> Result<Arc<Process>, String> {
        let mut running = held(&self.running);
        running.retain(|(_, p)| p.strong_count() > 0);
        let found = running.iter().filter(|(p, _)| p == plugin);
        let mut found = found.filter_map(|(_, p)| p.upgrade());
        if let Some(it) = found.find(|p| p.fate.usable()) {
            return Ok(it);
        }
        let it = Arc::new(Process::start(&self.program, self.wake.clone())?);
        running.push((plugin.clone(), Arc::downgrade(&it)));
        Ok(it)
    }

    /// How many are running, and what their process ids are.
    pub fn running(&self) -> Vec<(PluginRef, u32)> {
        let running = held(&self.running);
        let alive = |p: &Weak<Process>| p.upgrade().filter(|p| p.fate.usable());
        let each = running.iter();
        each.filter_map(|(r, p)| Some((r.clone(), alive(p)?.fate.pid)))
            .collect()
    }
}

pub(crate) const NONSENSE: &str = "its process said something that makes no sense";

/// One plugin of a process: the memory it plays through, and the process for as
/// long as either half of the plugin is there.
pub(crate) struct Berth {
    pub map: Arc<Map>,
    pub number: u32,
    /// How many blocks it has not been there for.
    lates: AtomicU32,
    pub process: Arc<Process>,
}

impl Berth {
    /// A block went by without it.
    pub fn late(&self) {
        self.lates.fetch_add(1, Ordering::Relaxed);
    }

    pub fn lates(&self) -> u32 {
        self.lates.load(Ordering::Relaxed)
    }

    /// It is not going to answer. From the audio thread: this only says so, to
    /// the thread that waits for the end.
    pub fn give_up(&self) {
        self.process.fate.stop();
    }
}

impl Drop for Berth {
    fn drop(&mut self) {
        held(&self.process.fate.berths).retain(|(n, _)| *n != self.number);
    }
}

/// What nobody asked, of one plugin.
#[derive(Default)]
pub(crate) struct News {
    pub closed: bool,
    pub resize: Option<(u32, u32)>,
    pub edits: Vec<(u32, f64)>,
    pub state: Option<Vec<u8>>,
    pub stale: bool,
    pub latency: Option<u32>,
}

struct Line {
    wire: Wire,
    /// The number of the last question.
    asked: u32,
    /// One it did not answer in time, and what came of the last that it did.
    owed: Option<u32>,
    answer: Option<(u32, Vec<u8>)>,
    greeted: bool,
    closed: bool,
    news: BTreeMap<u32, News>,
}

/// A plugin's process, and the slow connection to it.
pub(crate) struct Process {
    line: Mutex<Line>,
    fate: Arc<Fate>,
    numbers: AtomicU32,
}

/// How it ends, shared with the thread that waits for that.
struct Fate {
    pid: u32,
    /// Written to when the waiting thread is to look at the two below.
    poke: OwnedFd,
    /// Stop it: it does not answer. Leave it to leave: we are done with it.
    stop: AtomicBool,
    leaving: AtomicBool,
    ended: OnceLock<String>,
    berths: Mutex<Vec<(u32, Weak<Berth>)>>,
}

impl Fate {
    fn usable(&self) -> bool {
        self.ended.get().is_none() && !self.stop.load(Ordering::Acquire)
    }

    /// Neither waits nor allocates.
    fn stop(&self) {
        if !self.stop.swap(true, Ordering::AcqRel) {
            self.poke();
        }
    }

    fn poke(&self) {
        let one = 1u64.to_ne_bytes();
        // SAFETY: eight bytes into a counter that takes eight, and whose writes
        // do not wait.
        unsafe { libc::write(self.poke.as_raw_fd(), one.as_ptr().cast(), 8) };
    }
}

impl Process {
    fn start(program: &Program, wake: Option<Wake>) -> Result<Process, String> {
        let why = |e: std::io::Error| format!("no process could be started for it: {e}");
        let (ours, theirs) = UnixStream::pair().map_err(why)?;
        let mut child = Command::new(&program.path)
            .arg0("applause-plugin")
            .args(&program.args)
            .envs(program.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::from(OwnedFd::from(theirs)))
            // What plugins print is for whoever started this from a terminal,
            // and not a part of what a command's output is read for.
            .stdout(Stdio::from(std::io::stderr()))
            // So that its helpers can be ended with it.
            .process_group(0)
            .spawn()
            .map_err(why)?;
        let made = (|| {
            let pid = child.id();
            // SAFETY: a call that makes a descriptor of a process that is ours
            // and has not been waited for, so the number is still its own.
            let watch = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
            // SAFETY: a counter, made here.
            let poke = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
            if watch < 0 || poke < 0 {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: both just made, and owned by nobody yet.
            let (watch, poke) = unsafe {
                (
                    OwnedFd::from_raw_fd(watch as libc::c_int),
                    OwnedFd::from_raw_fd(poke),
                )
            };
            let fate = Arc::new(Fate {
                pid,
                poke,
                stop: AtomicBool::new(false),
                leaving: AtomicBool::new(false),
                ended: OnceLock::new(),
                berths: Mutex::default(),
            });
            Ok((watch, fate, Wire::new(ours)?))
        })();
        let (watch, fate, wire) = match made {
            Ok(made) => made,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(why(e));
            }
        };
        let theirs = Arc::clone(&fate);
        let waits = std::thread::Builder::new()
            .name("plugin-watch".into())
            .stack_size(128 * 1024)
            .spawn(move || attend(child, watch, &theirs, wake));
        clock::count(true);
        let process = Process {
            line: Mutex::new(Line {
                wire,
                asked: 0,
                owed: None,
                answer: None,
                greeted: false,
                closed: false,
                news: BTreeMap::new(),
            }),
            fate,
            numbers: AtomicU32::new(1),
        };
        waits.map_err(why)?;
        process.greet()?;
        Ok(process)
    }

    /// Wait for it to say what it is. What answers may be a program whose `main`
    /// never asks whether it is one of these.
    fn greet(&self) -> Result<(), String> {
        let until = Instant::now() + HELLO;
        let mut line = held(&self.line);
        loop {
            line.take_in()?;
            if line.greeted {
                return Ok(());
            }
            if line.closed {
                drop(line);
                return Err(self.epitaph());
            }
            if Instant::now() >= until {
                self.fate.stop();
                return Err("the process started for it never said hello".into());
            }
            line.wire.wait(100);
        }
    }

    /// How it ended, if it has.
    pub fn ended(&self) -> Option<&str> {
        self.fate.ended.get().map(String::as_str)
    }

    /// Whether it has been asked something that it has not answered in time.
    pub fn is_quiet(&self) -> bool {
        held(&self.line).owed.is_some()
    }

    /// How it ended, of one whose socket has closed. The thread that waits for it
    /// is told a moment later, and longer if the system is writing down what it
    /// looked like.
    fn epitaph(&self) -> String {
        let until = Instant::now() + Duration::from_millis(500);
        while self.ended().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.ended().unwrap_or("its process has ended").to_string()
    }

    /// Tell it something that has no answer.
    pub fn tell(&self, plugin: u32, kind: u8, body: &[u8]) {
        let mut line = held(&self.line);
        line.wire.say(0, plugin, kind, body);
        // What does not go now goes with the next, and an error is an end that
        // somebody else will see.
        let _ = line.wire.flush();
    }

    /// Ask it something, and wait for the answer for `limit` at the longest. One
    /// that is already late with another answer is not asked.
    pub fn ask(
        &self,
        plugin: u32,
        kind: u8,
        body: &[u8],
        fd: Option<BorrowedFd>,
        limit: Duration,
    ) -> Result<Vec<u8>, String> {
        if let Some(how) = self.ended() {
            return Err(how.into());
        }
        let until = Instant::now() + limit;
        let mut line = held(&self.line);
        line.take_in()?;
        if line.owed.is_some() && !line.closed {
            return Err(QUIET.into());
        }
        line.asked = (line.asked + 1).max(1);
        let question = line.asked;
        line.wire.say(question, plugin, kind, body);
        let mut sent = match fd {
            Some(fd) => line.wire.flush_with(fd),
            None => line.wire.flush(),
        };
        loop {
            if sent.is_err() || line.closed {
                drop(line);
                return Err(self.epitaph());
            }
            if let Some((_, answer)) = line.answer.take_if(|(q, _)| *q == question) {
                return Ok(answer);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                line.owed = Some(question);
                return Err(QUIET.into());
            }
            line.wire.wait(left.as_millis().clamp(1, 1000) as i32);
            sent = line.wire.flush();
            line.take_in()?;
        }
    }

    /// What has been said of `plugin` since this was last called.
    pub fn news(&self, plugin: u32) -> Option<News> {
        let mut line = held(&self.line);
        let _ = line.wire.flush();
        let _ = line.take_in();
        line.news.remove(&plugin)
    }
}

pub(crate) const QUIET: &str = "the plugin is not answering";

impl Drop for Process {
    fn drop(&mut self) {
        self.fate.leaving.store(true, Ordering::Release);
        let line = self.line.get_mut().unwrap_or_else(|e| e.into_inner());
        let _ = line.wire.socket().shutdown(std::net::Shutdown::Both);
        self.fate.poke();
        clock::count(false);
    }
}

impl Line {
    /// Read what has come, without waiting, and put each thing where it belongs.
    fn take_in(&mut self) -> Result<(), String> {
        if !self.closed && !matches!(self.wire.read(), Ok(true)) {
            self.closed = true;
        }
        while let Some(m) = self.wire.next()? {
            let mut body = In(&m.body);
            match m.kind {
                say::HELLO => {
                    if body.u32() != Some(VERSION) {
                        return Err("its process is of another version".into());
                    }
                    self.greeted = true;
                }
                say::ANSWER if self.owed == Some(m.question) => self.owed = None,
                say::ANSWER => self.answer = Some((m.question, m.body)),
                say::TICK => {
                    let Some((closed, resize, n)) =
                        (|| Some((body.yes()?, body.size()?, body.u32()?)))()
                    else {
                        continue;
                    };
                    let news = self.news.entry(m.plugin).or_default();
                    news.closed |= closed;
                    news.resize = resize.or(news.resize);
                    let edits = (0..n).map_while(|_| Some((body.u32()?, body.f64()?)));
                    news.edits.extend(edits);
                    news.stale |= body.yes() == Some(true);
                    let late = body.yes() == Some(true);
                    news.latency = body.u32().filter(|_| late).or(news.latency);
                }
                say::STATE => self.news.entry(m.plugin).or_default().state = Some(m.body),
                _ => {}
            }
        }
        Ok(())
    }
}

/// Wait for a process to end, and say how it did.
fn attend(mut child: Child, watch: OwnedFd, fate: &Fate, wake: Option<Wake>) {
    let pid = fate.pid as libc::pid_t;
    let group = || {
        // SAFETY: a signal to the group the child leads. The child has not been
        // waited for, so the number is its own.
        unsafe { libc::kill(-pid, libc::SIGKILL) };
    };
    let mut until: Option<Instant> = None;
    loop {
        let on = |fd: &OwnedFd| libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let mut both = [on(&watch), on(&fate.poke)];
        let ms = until.map_or(-1, |at| {
            at.saturating_duration_since(Instant::now()).as_millis() as i32 + 1
        });
        // SAFETY: two descriptors that live as long as this.
        unsafe { libc::poll(both.as_mut_ptr(), 2, ms) };
        if both[0].revents != 0 {
            break;
        }
        if both[1].revents != 0 {
            let mut eight = [0u8; 8];
            // SAFETY: eight bytes out of a counter that gives eight.
            unsafe { libc::read(fate.poke.as_raw_fd(), eight.as_mut_ptr().cast(), 8) };
        }
        if fate.stop.load(Ordering::Acquire) || until.is_some_and(|at| Instant::now() >= at) {
            group();
            until = None;
        } else if fate.leaving.load(Ordering::Acquire) {
            until.get_or_insert_with(|| Instant::now() + LEAVE);
        }
    }
    // What it started, before the number can be anybody else's.
    group();
    let status = child.wait();
    let berths: Vec<_> = held(&fate.berths).iter().map(|(_, b)| b.clone()).collect();
    let berths: Vec<_> = berths.iter().filter_map(Weak::upgrade).collect();
    let said = berths.iter().find_map(|b| b.map.said_signal());
    let how = match status {
        _ if fate.stop.load(Ordering::Acquire) => {
            "it stopped answering, so its process was stopped".to_string()
        }
        Ok(status) => match said.or(status.signal()) {
            Some(signal) => format!("it crashed ({})", name_of(signal)),
            None => format!("it ended its own process ({status})"),
        },
        Err(e) => format!("its process ended ({e})"),
    };
    let _ = fate.ended.set(how);
    for b in &berths {
        b.map.say_gone();
    }
    // Before the berths: the last of them ends the process, which waits for us
    // to have nothing more to do with it.
    if let Some(wake) = wake.filter(|_| !fate.leaving.load(Ordering::Acquire)) {
        wake();
    }
}

/// A signal, in words.
fn name_of(signal: i32) -> String {
    let what = match signal {
        libc::SIGSEGV => "it used memory that was not its own",
        libc::SIGBUS => "it used memory that was not there",
        libc::SIGABRT => "it gave up by itself",
        libc::SIGFPE => "it divided by zero",
        libc::SIGILL => "it ran something that is not code",
        libc::SIGKILL => "something stopped its process",
        _ => return format!("signal {signal}"),
    };
    format!("{what}, signal {signal}")
}
