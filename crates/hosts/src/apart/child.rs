//! **The plugin's process.** This program, started again to hold every copy of
//! one plugin and to be the one that ends when it crashes.
//!
//! It has the threads a host has. The main one makes the plugins, keeps their
//! handles and runs their editors, and is where they are taken apart
//! ([`crate::ending`]). Each copy has a thread that plays it and does nothing
//! else. A third kind waits for the other process to end.
//!
//! It opens no sound card and no window: an editor draws into one that is handed
//! to it by number, and X does not mind whose process that is.
//!
//! # It does not outlive the other
//!
//! When that ends, in whatever way, the kernel closes its end of the socket, and
//! a thread that does nothing but watch for it ends this process and whatever a
//! plugin has started in it. Not the main thread, which may be the one that
//! hangs. Nothing of a plugin's own is run on the way out.
//!
//! # What it sends unasked
//!
//! What editors report, and **the plugin's state, now and then**, because after a
//! crash there is nobody to ask. The parameters need none of that, since the
//! project has them; this is for the rest, which is what is changed in an
//! editor. So a state is taken while an editor is open, or after the plugin has
//! moved something of its own, no more often than every [`EVERY`], and less often
//! from one that takes long over it ([`SHARE`]): a state is put together on the
//! main thread, beside the playing, but a plugin may well lock one against the
//! other. One that has not changed is not sent.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use applause_plugin::{
    NoteEvent, Outs, ParamInfo, Plugin, PluginKind, PluginRef, SongPosition, MAX_BLOCK, OUTS,
};

use super::block::{self, how, op, Answerer, Map};
use super::clock;
use super::wire::{say, In, Message, Out, Wire};
use crate::{GuiHome, GuiTick, HostWindow, Instantiated, PluginHandle};

/// The argument that makes this program a plugin's process, as its first.
pub const FLAG: &str = "--applause-plugin-process";

/// Of what is said and of what is shared. The other side is the same program, so
/// this is only there to be certain.
pub(crate) const VERSION: u32 = 3;

/// The least there is between two looks at a plugin's state, how many times as
/// long as it took it is then left alone, and the longest between two looks at
/// one that does not change.
const EVERY: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 10_000 });
const SHARE: u32 = 200;
const SELDOM: Duration = Duration::from_secs(60);

/// How often an editor is called back while it is open: as the window's own event
/// loop does at its quickest. And the rest, shortly after something was asked,
/// and otherwise.
const OPEN: i32 = 7;
const SOON: i32 = 20;
const IDLE: i32 = 500;

/// Be a plugin's process, if this one was started as one, and do not return.
///
/// To be called first thing in `main`, before there is a window, a sound card
/// or anything else that a process is better off without.
pub fn run_if_child() {
    if std::env::args().nth(1).as_deref() == Some(FLAG) {
        run(&made);
    }
}

/// A plugin as it is made anywhere else.
pub fn made(
    plugin: &PluginRef,
    sample_rate: f32,
    block: usize,
    outs: bool,
) -> Result<Made, String> {
    crate::instantiate_plugin_ref(plugin, sample_rate, block, outs).map(Made::from)
}

/// How a plugin is made from its name, a sample rate and a block size.
pub type Make<'a> = &'a dyn Fn(&PluginRef, f32, usize, bool) -> Result<Made, String>;

/// A plugin, in its two halves.
pub struct Made {
    pub plugin: Box<dyn Plugin>,
    pub main: Option<Box<dyn MainHalf>>,
}

/// The half of a plugin that the main thread keeps: what a [`PluginHandle`] can
/// be asked. A trait so that what is above this crate can be tested with a plugin
/// that crashes and a process that is real, and with nothing installed.
pub trait MainHalf {
    fn save(&mut self) -> Option<Vec<u8>> {
        None
    }
    fn load(&mut self, _chunk: &[u8]) -> bool {
        false
    }
    fn note_names(&mut self) -> Vec<(u8, String)> {
        Vec::new()
    }
    fn param_list(&mut self) -> Option<Vec<ParamInfo>> {
        None
    }
    fn read_params(
        &mut self,
        params: &mut [ParamInfo],
        _skip: &dyn Fn(u32) -> bool,
        _until: Instant,
    ) -> usize {
        params.len()
    }
    fn push_param(&mut self, _param: u32, _value: f32) {}
    fn gui_home(&mut self) -> Result<GuiHome, String> {
        Err("this plugin has no editor".into())
    }
    fn open_gui(
        &mut self,
        _window: Option<HostWindow>,
        _title: &str,
        _initial: &[(u32, f32)],
    ) -> Result<Option<(u32, u32)>, String> {
        Err("this plugin has no editor".into())
    }
    fn gui_visible(&self) -> bool {
        false
    }
    fn hide_gui(&mut self) -> bool {
        false
    }
    fn close_gui(&mut self) {}
    fn pump_gui(&mut self) -> GuiTick {
        GuiTick::default()
    }
}

impl From<Instantiated> for Made {
    fn from(made: Instantiated) -> Self {
        let main = made.handle.map(|h| Box::new(h) as Box<dyn MainHalf>);
        Made {
            plugin: made.plugin,
            main,
        }
    }
}

impl MainHalf for PluginHandle {
    fn save(&mut self) -> Option<Vec<u8>> {
        crate::save_handle_state(self)
    }
    fn load(&mut self, chunk: &[u8]) -> bool {
        crate::load_handle_state(self, chunk)
    }
    fn note_names(&mut self) -> Vec<(u8, String)> {
        PluginHandle::note_names(self)
    }
    fn param_list(&mut self) -> Option<Vec<ParamInfo>> {
        PluginHandle::param_list(self)
    }
    fn read_params(
        &mut self,
        params: &mut [ParamInfo],
        skip: &dyn Fn(u32) -> bool,
        until: Instant,
    ) -> usize {
        PluginHandle::read_params(self, params, skip, until)
    }
    fn push_param(&mut self, param: u32, value: f32) {
        PluginHandle::push_param(self, param, value);
    }
    fn gui_home(&mut self) -> Result<GuiHome, String> {
        PluginHandle::gui_home(self)
    }
    fn open_gui(
        &mut self,
        window: Option<HostWindow>,
        title: &str,
        initial: &[(u32, f32)],
    ) -> Result<Option<(u32, u32)>, String> {
        PluginHandle::open_gui(self, window, title, initial)
    }
    fn gui_visible(&self) -> bool {
        PluginHandle::gui_visible(self)
    }
    fn hide_gui(&mut self) -> bool {
        PluginHandle::hide_gui(self)
    }
    fn close_gui(&mut self) {
        PluginHandle::close_gui(self);
    }
    fn pump_gui(&mut self) -> GuiTick {
        PluginHandle::pump_gui(self)
    }
}

/// Be one, making plugins with `make`.
pub fn run(make: Make) -> ! {
    let status = match connection() {
        Ok(wire) => {
            say_how_it_ends();
            Child::new(wire).serve(make);
            0
        }
        Err(why) => {
            eprintln!("a plugin's process was started by hand, or badly: {why}");
            2
        }
    };
    crate::leave(status)
}

/// The socket, out of the way of plugins, which may read their standard input
/// or hand it on.
fn connection() -> std::io::Result<Wire> {
    // SAFETY: plain calls about descriptors; the two made here are owned here,
    // and 0 is left as an empty file, which is what a program expects.
    let socket = unsafe {
        let fd = libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 3);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let nothing = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
        if nothing >= 0 {
            libc::dup2(nothing, 0);
            libc::close(nothing);
        }
        libc::prctl(libc::PR_SET_NAME, c"applause-plugin".as_ptr());
        UnixStream::from(OwnedFd::from_raw_fd(fd))
    };
    let parent = std::os::unix::process::parent_id();
    let watched = socket.try_clone()?;
    std::thread::Builder::new()
        .name("parent-watch".into())
        .stack_size(64 * 1024)
        .spawn(move || end_with(parent, &watched))?;
    Wire::new(socket)
}

/// Wait for the process that started this one to end, and end.
fn end_with(parent: u32, socket: &UnixStream) -> ! {
    loop {
        let mut on = libc::pollfd {
            fd: socket.as_raw_fd(),
            events: libc::POLLRDHUP,
            revents: 0,
        };
        // Now and then without being told: a copy of the other process that
        // never became another program would keep its end open.
        // SAFETY: one live descriptor.
        unsafe { libc::poll(&mut on, 1, 2000) };
        if on.revents != 0 || std::os::unix::process::parent_id() != parent {
            // SAFETY: signals the group this process leads, if it does lead
            // one, and ends.
            unsafe {
                if libc::getpgrp() == libc::getpid() {
                    libc::kill(0, libc::SIGKILL);
                }
                libc::_exit(0);
            }
        }
    }
}

// --- crashing -----------------------------------------------------------------

/// The memory of each plugin here, for a signal handler to find.
static MAPS: [AtomicPtr<Map>; 256] = [const { AtomicPtr::new(std::ptr::null_mut()) }; 256];

/// Let whoever waits for a block know at once when this process is about to end.
/// The system tells the other side as well, but only when the process is gone,
/// which takes seconds if it writes down what it looked like first.
fn say_how_it_ends() {
    extern "C" fn ending(signal: libc::c_int) {
        for map in &MAPS {
            // SAFETY: what is in there is leaked, and never freed.
            if let Some(map) = unsafe { map.load(Ordering::Acquire).as_ref() } {
                map.say_signal(signal);
            }
        }
        // SAFETY: both may be called here. The signal is held back until this
        // returns, and then does what it would have done without us.
        unsafe {
            libc::signal(signal, libc::SIG_DFL);
            libc::raise(signal);
        }
    }
    for signal in [
        libc::SIGSEGV,
        libc::SIGBUS,
        libc::SIGABRT,
        libc::SIGFPE,
        libc::SIGILL,
    ] {
        // SAFETY: a handler that only does what one may, on the stack set aside
        // for it if there is one, since this one may be what has run out.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = ending as extern "C" fn(libc::c_int) as libc::sighandler_t;
            action.sa_flags = libc::SA_ONSTACK;
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

// --- playing ------------------------------------------------------------------

/// Play `plugin` until it is let go of.
fn play(mut plugin: Box<dyn Plugin>, map: Arc<Map>, stirred: &AtomicBool) {
    let mut answers = Answerer::new(map);
    let mut notes: Vec<NoteEvent> = Vec::with_capacity(block::NOTES);
    let mut song: Vec<SongPosition> = Vec::with_capacity(block::SONG);
    let mut apart: Vec<[Vec<f32>; 2]> = vec![[(); 2].map(|_| vec![0.0; MAX_BLOCK]); OUTS];
    let mut edits: VecDeque<block::Edit> = VecDeque::with_capacity(8 * block::EDITS);
    // Ahead of everything that is not sound from the start, though not yet as
    // whoever asks: on a busy machine the first block is otherwise late for as
    // many as were just made. It sleeps until then.
    let mut runs_as = clock::run_as(libc::SCHED_FIFO, 1);
    let mut playing = true;
    while playing {
        answers.answer(|to, sound, from| {
            from.edits_n = 0;
            if to.op == op::END {
                playing = false;
                return;
            }
            let wanted = (to.policy, to.priority);
            if to.op == op::PLAY && wanted != runs_as {
                // Remembered as asked for, or one the system refuses would be
                // asked for again every block.
                clock::run_as(wanted.0, wanted.1);
                runs_as = wanted;
            }
            let moves = (to.moves_n as usize).min(block::MOVES);
            for m in &to.moves[..moves] {
                match m.how {
                    how::TURN => plugin.turn(m.id, m.value),
                    how::HUSH => plugin.all_notes_off(),
                    _ => plugin.set_param(m.id, m.value),
                }
            }
            if to.op == op::PLAY {
                let n = (to.frames as usize).min(MAX_BLOCK);
                notes.clear();
                let count = (to.notes_n as usize).min(block::NOTES);
                let said = to.notes[..count].iter();
                notes.extend(said.filter_map(|note| note.event(n as u32)));
                let count = (to.song_n as usize).min(block::SONG);
                if count > 0 {
                    song.clear();
                    song.extend(to.song[..count].iter().map(|at| at.position()));
                    plugin.set_song(&song);
                }
                if to.keyed != 0 {
                    plugin.set_sidechain(&to.key[..n]);
                }
                let (l, r) = (&mut sound.l[..n], &mut sound.r[..n]);
                let count = (to.outs_n as usize).min(OUTS);
                let mut ids = [0; OUTS];
                for (k, id) in to.outs[..count].iter().enumerate() {
                    ids[k] = *id as u16;
                    apart[k].iter_mut().for_each(|side| side[..n].fill(0.0));
                }
                plugin.process_outs(l, r, &notes, &mut Outs::new(&ids[..count], &mut apart));
                for (to, from) in sound.outs.iter_mut().zip(&apart).take(count) {
                    to.iter_mut().zip(from).for_each(|(to, x)| to[..n].copy_from_slice(&x[..n]));
                }
                plugin.take_param_edits(&mut |id, value| {
                    if edits.len() < edits.capacity() {
                        edits.push_back(block::Edit { id, value });
                    }
                });
                // What there is no room for goes with the next block.
                for (slot, edit) in from.edits.iter_mut().zip(edits.iter()) {
                    *slot = *edit;
                    from.edits_n += 1;
                }
                edits.drain(..from.edits_n as usize);
                if from.edits_n > 0 {
                    stirred.store(true, Ordering::Relaxed);
                }
            }
            from.latency = plugin.latency();
        });
    }
    // Here, where it was played: the engine's half of every format expects that.
    drop(plugin);
}

/// One copy of the plugin.
struct Here {
    number: u32,
    map: Arc<Map>,
    main: Option<Box<dyn MainHalf>>,
    /// It has moved something of its own since its state was last taken.
    stirred: Arc<AtomicBool>,
    look: Look,
}

/// When to look at a plugin's state again, and what it was.
struct Look {
    next: Instant,
    every: Duration,
    last: Option<u64>,
}

struct Child {
    wire: Wire,
    plugins: Vec<Here>,
    /// When something was last asked.
    asked: Instant,
}

impl Child {
    fn new(mut wire: Wire) -> Self {
        let mut hello = Out::default();
        hello.u32(VERSION);
        wire.say(0, 0, say::HELLO, &hello.0);
        Self {
            wire,
            plugins: Vec::new(),
            asked: Instant::now(),
        }
    }

    /// Do what is asked until nobody is there to ask.
    fn serve(mut self, make: Make) {
        loop {
            if self.wire.flush().is_err() || !matches!(self.wire.read(), Ok(true)) {
                return;
            }
            loop {
                match self.wire.next() {
                    Ok(Some(message)) => {
                        self.asked = Instant::now();
                        self.hear(message, make);
                    }
                    Ok(None) => break,
                    Err(_) => return,
                }
            }
            self.tick();
            let shown = |p: &Here| p.main.as_ref().is_some_and(|m| m.gui_visible());
            let ms = match self.asked.elapsed() < Duration::from_secs(1) {
                _ if self.plugins.iter().any(shown) => OPEN,
                true => SOON,
                false => IDLE,
            };
            if self.wire.flush().is_ok() {
                self.wire.wait(ms);
            }
        }
    }

    /// What has to be done whether or not anybody asks.
    fn tick(&mut self) {
        crate::tidy();
        let now = Instant::now();
        for p in &mut self.plugins {
            let Some(main) = &mut p.main else {
                continue;
            };
            let tick = main.pump_gui();
            if tick != GuiTick::default() {
                p.stirred
                    .fetch_or(!tick.edits.is_empty(), Ordering::Relaxed);
                let mut body = Out::default();
                body.yes(tick.closed).size(tick.resize);
                body.u32(tick.edits.len() as u32);
                for &(id, value) in &tick.edits {
                    body.u32(id).f64(value);
                }
                body.yes(tick.stale).yes(tick.latency.is_some());
                body.u32(tick.latency.unwrap_or(0));
                self.wire.say(0, p.number, say::TICK, &body.0);
            }
            if now >= p.look.next {
                let open = main.gui_visible();
                if open || p.stirred.swap(false, Ordering::Relaxed) {
                    if let Some(state) = p.look.at(&mut **main) {
                        self.wire.say(0, p.number, say::STATE, &state);
                    }
                }
            }
        }
    }

    fn hear(&mut self, m: Message, make: Make) {
        let mut out = Out::default();
        if m.kind == say::MAKE {
            let made = self.make(&m, make);
            out.outcome(&made, |out, about| {
                out.0.extend(about);
            });
            return self.answer(&m, &out);
        }
        let Some(at) = self.plugins.iter().position(|p| p.number == m.plugin) else {
            return self.answer(&m, &out);
        };
        if m.kind == say::LET_GO {
            // Its own thread has been told by the engine's half, or will be.
            drop(self.plugins.remove(at));
            return;
        }
        let p = &mut self.plugins[at];
        let Some(main) = &mut p.main else {
            out.yes(false);
            return self.answer(&m, &out);
        };
        match say_to(&mut **main, &m, &mut out) {
            Some(()) => {}
            None => out.0.clear(),
        }
        match m.kind {
            // What was just changed in there is worth having soon.
            say::GUI_HIDE | say::GUI_CLOSE => {
                p.stirred.store(true, Ordering::Relaxed);
                p.look.next = Instant::now() + Duration::from_secs(1);
            }
            say::SAVE | say::LOAD => p.look.later(),
            _ => {}
        }
        if m.question != 0 {
            self.answer(&m, &out);
        }
    }

    fn answer(&mut self, m: &Message, out: &Out) {
        self.wire.say(m.question, m.plugin, say::ANSWER, &out.0);
    }

    /// Make one, and begin to play it. What it says of itself.
    fn make(&mut self, m: &Message, make: Make) -> Result<Vec<u8>, String> {
        let fd = self.wire.take_fd().ok_or("no shared memory came with it")?;
        let map = Map::open(fd.as_fd())?;
        let mut said = In(&m.body);
        let asked = (|| Some((said.plugin()?, said.f32()?, said.u32()?, said.yes()?)))();
        let (plugin, rate, block, outs) = asked.ok_or(super::process::NONSENSE)?;
        let made = catch_unwind(AssertUnwindSafe(|| make(&plugin, rate, block as usize, outs)));
        let made = made.map_err(|_| "it could not be made".to_string())??;
        let (plugin, main) = (made.plugin, made.main);

        let mut about = Out::default();
        about.yes(plugin.kind() == PluginKind::Instrument);
        about.text(plugin.name()).yes(plugin.follows_song());
        about.u32(plugin.latency()).params(&plugin.params());
        let outs = plugin.outs();
        about.u32(outs.len() as u32);
        for out in &outs {
            about.u32(out.id.into()).text(&out.name);
        }

        // One of these is kept until the process ends, which is when its last
        // plugin goes: the handler of a signal that comes as one goes may be
        // reading it.
        let map = Arc::new(map);
        std::mem::forget(Arc::clone(&map));
        let free = |slot: &&AtomicPtr<Map>| {
            let (none, this) = (std::ptr::null_mut(), Arc::as_ptr(&map).cast_mut());
            let (yes, no) = (Ordering::AcqRel, Ordering::Relaxed);
            slot.compare_exchange(none, this, yes, no).is_ok()
        };
        let _ = MAPS.iter().find(free);
        let stirred = Arc::new(AtomicBool::new(false));
        let (theirs, playing) = (Arc::clone(&stirred), Arc::clone(&map));
        let thread = std::thread::Builder::new().name("plugin-audio".into());
        // As much as a program's first thread has: some plugins count on it.
        let thread = thread.stack_size(8 << 20).spawn(move || {
            let played = catch_unwind(AssertUnwindSafe(|| play(plugin, playing, &theirs)));
            if played.is_err() {
                std::process::abort();
            }
        });
        thread.map_err(|e| format!("no thread to play it on: {e}"))?;
        self.plugins.push(Here {
            number: m.plugin,
            map,
            main,
            stirred,
            look: Look {
                next: Instant::now() + EVERY,
                every: EVERY,
                last: None,
            },
        });
        Ok(about.0)
    }
}

impl Drop for Here {
    fn drop(&mut self) {
        let this = Arc::as_ptr(&self.map).cast_mut();
        for slot in &MAPS {
            let (yes, no) = (Ordering::AcqRel, Ordering::Relaxed);
            let _ = slot.compare_exchange(this, std::ptr::null_mut(), yes, no);
        }
    }
}

impl Look {
    /// The plugin's state, if it is another than last time.
    fn at(&mut self, main: &mut dyn MainHalf) -> Option<Vec<u8>> {
        let from = Instant::now();
        let state = main.save();
        let took = from.elapsed();
        let same = state.as_ref().is_some_and(|state| {
            let mut sum = DefaultHasher::new();
            state.hash(&mut sum);
            let sum = Some(sum.finish());
            std::mem::replace(&mut self.last, sum) == sum
        });
        self.every = match same {
            true => self.every * 2,
            false => EVERY,
        };
        self.later();
        self.next = self.next.max(Instant::now() + took * SHARE);
        state.filter(|_| !same)
    }

    /// Somebody else has just seen it.
    fn later(&mut self) {
        self.every = self.every.clamp(EVERY, SELDOM);
        self.next = Instant::now() + self.every;
    }
}

/// Do what `m` says with `main`, and write down what came of it. `None` is a
/// message that cannot be read.
fn say_to(main: &mut dyn MainHalf, m: &Message, out: &mut Out) -> Option<()> {
    let mut body = In(&m.body);
    match m.kind {
        say::LOAD => {
            let taken = main.load(body.bytes()?);
            out.yes(taken);
        }
        say::SAVE => {
            let state = main.save();
            out.yes(state.is_some()).bytes(&state.unwrap_or_default());
        }
        say::NOTE_NAMES => {
            let names = main.note_names();
            out.u32(names.len() as u32);
            for (key, name) in &names {
                out.u32((*key).into()).text(name);
            }
        }
        say::PARAM_LIST => {
            let list = main.param_list();
            out.yes(list.is_some()).params(&list.unwrap_or_default());
        }
        say::READ_PARAMS => {
            let until = Instant::now() + Duration::from_micros(body.u32()?.into());
            let (mut list, mut skip) = (Vec::new(), Vec::new());
            for _ in 0..body.u32()? {
                let (id, value) = (body.u32()?, body.f32()?);
                list.push(ParamInfo::new(id, "", 0.0, 1.0, value));
                if body.yes()? {
                    skip.push(id);
                }
            }
            let n = main.read_params(&mut list, &|id| skip.contains(&id), until);
            let n = n.min(list.len());
            out.u32(n as u32);
            for p in &list[..n] {
                out.f32(p.value);
            }
        }
        say::PUSH_PARAM => main.push_param(body.u32()?, body.f32()?),
        say::GUI_HOME => {
            out.outcome(&main.gui_home(), |out, home| {
                out.yes(*home == GuiHome::Embedded);
            });
        }
        say::GUI_OPEN => {
            let window = match body.yes()? {
                true => Some(HostWindow {
                    x11: body.u64()? as _,
                    scale: Some(body.f64()?).filter(|s| *s > 0.0),
                }),
                false => None,
            };
            let title = body.text()?;
            let n = body.u32()?;
            let each = (0..n).map(|_| Some((body.u32()?, body.f32()?)));
            let initial: Vec<(u32, f32)> = each.collect::<Option<_>>()?;
            let size = main.open_gui(window, &title, &initial);
            out.outcome(&size, |out, size| {
                out.size(*size);
            });
        }
        say::GUI_HIDE => {
            out.yes(main.hide_gui());
        }
        say::GUI_CLOSE => main.close_gui(),
        _ => return None,
    }
    Some(())
}
