//! **Instruments outside the machine**: the MIDI ports that are sent to, and the thread
//! that sends.
//!
//! The engine says what is played on them as it renders it, each message with when its
//! sample is asked for ([`Sent`]). That is some time before it is heard, and every
//! block is rendered at once, so somebody has to wait: a thread of its own here, which
//! has each message out when the sound it goes with leaves the machine.
//!
//! It also knows what is down on which instrument. Whoever played it can be taken off
//! its track, or the project closed, before it is let go of, and nobody else would.
//!
//! Which port an instrument is on is in the project ([`port_of`]), and which are sent
//! the clock is the machine's to remember. A port that is not there is looked for every
//! now and then.

use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use applause_dsp::external::port_of;
pub use applause_io::midi::Out;
use applause_midi::{clock, From, Sent};
use applause_model::Document;
use rtrb::{Consumer, RingBuffer};

use crate::audio::EngineCell;

/// Messages between two looks at the ring.
const ROOM: usize = 8192;
/// How often it is looked into, and so how late a message can be.
const LOOK: Duration = Duration::from_millis(1);
/// What is due later than this is a mistake, and goes at once.
const FAR: i32 = 5_000_000;
/// How often a port that is missing is looked for.
const AGAIN: Duration = Duration::from_secs(2);

/// Where ports come from: the machine, or a test.
pub trait Ports {
    fn list(&self) -> Vec<String>;
    fn open(&self, name: &str) -> Option<Box<dyn Out>>;
}

/// The ones there are.
pub struct Plugged;

impl Ports for Plugged {
    fn list(&self) -> Vec<String> {
        applause_io::midi::list_output_ports()
    }

    fn open(&self, name: &str) -> Option<Box<dyn Out>> {
        applause_io::midi::open_output_port(name).ok()
    }
}

/// A MIDI port's name without the ALSA client and port numbers on its end
/// (`… MIDI 1 28:0`), which the sequencer hands out afresh when a USB device
/// is plugged back in or the machine restarts. What a remembered port is
/// matched by, so a keyboard is still itself tomorrow.
pub fn port_key(name: &str) -> &str {
    let Some((head, tail)) = name.rsplit_once(' ') else {
        return name;
    };
    let number = |x: &str| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit());
    match tail.split_once(':').is_some_and(|(a, b)| number(a) && number(b)) {
        true => head,
        false => name,
    }
}

/// Whether two port names are the same port, by [`port_key`].
pub fn same_port(a: &str, b: &str) -> bool {
    port_key(a) == port_key(b)
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Due {
    at: i64,
    turn: u64,
    to: Option<u64>,
    data: [u8; 3],
    len: u8,
}

/// What the thread works from.
#[derive(Default)]
struct Desk {
    rx: Option<Consumer<Sent>>,
    /// The ports that are open, by the name they were asked for.
    ports: Vec<(String, Box<dyn Out>)>,
    routes: HashMap<u64, String>,
    clocks: Vec<String>,
    waiting: BinaryHeap<Reverse<Due>>,
    turn: u64,
    /// The keys that are down on each instrument, a bit each, by channel.
    down: HashMap<u64, [u128; 16]>,
    /// What sound each was asked for, for a port that is plugged in later.
    sounds: BTreeMap<(u64, u8, u8), ([u8; 3], u8)>,
    done: bool,
}

impl Desk {
    /// Take in what was said, and send what is due. How long there is until the next.
    fn work(&mut self, now: i64, lead: u32) -> Duration {
        let stamp = clock();
        while let Some(m) = self.rx.as_mut().and_then(|rx| rx.pop().ok()) {
            let to = match m.from {
                From::Hush => {
                    self.waiting.clear();
                    self.hush(|_| true);
                    continue;
                }
                From::Clock => None,
                From::Instrument(id) => Some(id),
            };
            let in_ = match m.at {
                0 => 0,
                at => at.wrapping_add(lead).wrapping_sub(stamp) as i32,
            };
            let in_ = if in_ > FAR { 0 } else { in_ };
            self.turn += 1;
            let due = Due { at: now + i64::from(in_), turn: self.turn, to, data: m.data, len: m.len };
            self.waiting.push(Reverse(due));
        }
        while let Some(Reverse(next)) = self.waiting.peek() {
            if next.at > now {
                return Duration::from_micros((next.at - now) as u64);
            }
            if let Some(Reverse(due)) = self.waiting.pop() {
                self.out(&due);
            }
        }
        LOOK
    }

    fn out(&mut self, due: &Due) {
        let message = &due.data[..usize::from(due.len)];
        let Some(id) = due.to else {
            for (name, port) in &mut self.ports {
                if self.clocks.contains(name) {
                    port.send(message);
                }
            }
            return;
        };
        if due.len == 0 {
            // Another instance from here on, which knows nothing of what is down.
            self.sounds.retain(|(of, ..), _| *of != id);
            return self.hush(|of| of == id);
        }
        let [status, first, second] = due.data;
        let bit = 1u128 << (first & 127);
        let down = &mut self.down.entry(id).or_default()[usize::from(status & 15)];
        match (status & 0xF0, first) {
            (0x90, _) if second > 0 => *down |= bit,
            (0x80 | 0x90, _) => *down &= !bit,
            (0xB0, 0 | 32) => {
                self.sounds.insert((id, status, first), (due.data, due.len));
            }
            (0xC0, _) => {
                self.sounds.insert((id, status, 0), (due.data, due.len));
            }
            _ => {}
        }
        if let Some(port) = self.port_of(id) {
            port.send(message);
        }
    }

    fn port_of(&mut self, id: u64) -> Option<&mut Box<dyn Out>> {
        let name = self.routes.get(&id)?;
        self.ports.iter_mut().find(|(n, _)| n == name).map(|(_, port)| port)
    }

    /// Let go of every key that is down on those.
    fn hush(&mut self, which: impl Fn(u64) -> bool) {
        let ids: Vec<u64> = self.down.keys().copied().filter(|id| which(*id)).collect();
        for id in ids {
            let down = self.down.remove(&id).unwrap_or_default();
            let Some(port) = self.port_of(id) else { continue };
            for (channel, keys) in (0..16u8).zip(down) {
                for key in (0..128u8).filter(|k| keys >> k & 1 == 1) {
                    port.send(&[0x80 | channel, key, 64]);
                }
            }
        }
    }

    /// Have `port` open under `name`, and the instruments on it on the sounds they were
    /// asked for.
    fn plug(&mut self, name: &str, mut port: Box<dyn Out>) {
        for (&(id, ..), (data, len)) in &self.sounds {
            if self.routes.get(&id).is_some_and(|n| n == name) {
                port.send(&data[..usize::from(*len)]);
            }
        }
        self.ports.push((name.to_string(), port));
    }
}

struct Shared {
    desk: Mutex<Desk>,
    /// From a sample being asked for to it being heard, in microseconds.
    lead: AtomicU32,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The session's end of it.
pub(crate) struct Outside {
    from: Box<dyn Ports>,
    /// Nothing, until something is to be sent.
    running: Option<(Arc<Shared>, JoinHandle<()>)>,
    routes: HashMap<u64, String>,
    clocks: Vec<String>,
    /// The ports that are wanted, and whether each is open.
    wanted: Vec<(String, bool)>,
    seen: Vec<String>,
    looked: Option<Instant>,
    /// When the ports that are wanted were last seen to.
    checked: Option<Instant>,
    /// Somebody wants to know what there is.
    asked: Cell<bool>,
    lead: u32,
    /// Another project is in front, and the ports are its to have.
    resting: bool,
}

impl Default for Outside {
    fn default() -> Self {
        Self {
            from: Box::new(Plugged),
            running: None,
            routes: HashMap::new(),
            clocks: Vec::new(),
            wanted: Vec::new(),
            seen: Vec::new(),
            looked: None,
            checked: None,
            asked: Cell::new(false),
            lead: 0,
            resting: false,
        }
    }
}

impl Outside {
    /// Have these ports instead of the machine's.
    pub fn pretend(&mut self, from: Box<dyn Ports>) {
        self.from = from;
        self.look();
    }

    fn look(&mut self) {
        self.seen = self.from.list();
        self.looked = Some(Instant::now());
    }

    fn stale(&self) -> bool {
        self.looked.is_none_or(|at| at.elapsed() > AGAIN)
    }

    /// The ports there were when they were last looked for, which they are again soon
    /// for having been asked after.
    pub fn seen(&self) -> &[String] {
        self.asked.set(true);
        &self.seen
    }

    /// Whether the port of this name is open.
    pub fn is_open(&self, name: &str) -> bool {
        self.wanted.iter().any(|(n, open)| *open && n == name)
    }

    pub fn clocks(&self) -> &[String] {
        &self.clocks
    }

    /// See to it that what `document` plays outside goes where it says.
    pub fn follow(&mut self, document: &Document, cell: &EngineCell) {
        if self.resting {
            return;
        }
        let played = document.strips().filter_map(|t| t.instrument.as_ref());
        let routes: HashMap<u64, String> = played
            .filter(|i| i.plugin.is_outside())
            .filter_map(|i| Some((i.id.0, port_of(i.state.as_deref())?.to_string())))
            .collect();
        if routes != self.routes {
            self.routes = routes;
            self.wire(cell);
        }
    }

    /// Send the clock to these ports.
    pub fn set_clocks(&mut self, clocks: Vec<String>, cell: &EngineCell) {
        if clocks != self.clocks {
            self.clocks = clocks;
            self.wire(cell);
            // Whether the engine has to say it at all.
            self.rewire(cell);
        }
    }

    /// Let go of the ports, for another project to have. Returns where the clock went.
    pub fn rest(&mut self) -> Vec<String> {
        self.stop();
        self.resting = true;
        self.routes.clear();
        self.wanted.clear();
        std::mem::take(&mut self.clocks)
    }

    /// Have them again.
    pub fn wake(&mut self, clocks: Vec<String>, document: &Document, cell: &EngineCell) {
        self.resting = false;
        self.follow(document, cell);
        self.set_clocks(clocks, cell);
    }

    fn wire(&mut self, cell: &EngineCell) {
        let mut names: Vec<&String> = self.routes.values().chain(&self.clocks).collect();
        names.sort();
        names.dedup();
        if names.is_empty() && self.running.is_none() {
            return;
        }
        let was = std::mem::take(&mut self.wanted);
        let is_open = |n: &str| was.iter().any(|(w, open)| *open && w == n);
        self.wanted = names.into_iter().map(|n| (n.clone(), is_open(n))).collect();
        if self.running.is_none() {
            let shared = Arc::new(Shared { desk: Mutex::default(), lead: AtomicU32::new(self.lead) });
            let theirs = Arc::clone(&shared);
            let named = thread::Builder::new().name("midi out".into());
            match named.spawn(move || send(&theirs)) {
                Ok(thread) => self.running = Some((shared, thread)),
                Err(e) => return eprintln!("MIDI out: {e}"),
            }
            self.rewire(cell);
        }
        if let Some((shared, _)) = &self.running {
            let mut desk = shared.desk();
            let (old, new) = (desk.routes.clone(), &self.routes);
            desk.hush(|id| old.get(&id) != new.get(&id));
            desk.sounds.retain(|(id, ..), _| new.contains_key(id));
            desk.routes = new.clone();
            desk.clocks.clone_from(&self.clocks);
            let wanted = &self.wanted;
            desk.ports.retain(|(n, _)| wanted.iter().any(|(w, _)| w == n));
        }
        self.open();
    }

    /// Open what is wanted and there, and let go of what is gone.
    fn open(&mut self) {
        let Some((shared, _)) = &self.running else { return };
        self.seen = self.from.list();
        self.looked = Some(Instant::now());
        self.checked = self.looked;
        for (name, open) in &mut self.wanted {
            // Under its own name first: two of one kind have only the numbers to
            // tell them apart.
            let there = self.seen.iter().find(|s| *s == name);
            let there = there.or_else(|| self.seen.iter().find(|s| same_port(s, name)));
            match (there, *open) {
                (Some(there), false) => {
                    if let Some(port) = self.from.open(there) {
                        shared.desk().plug(name, port);
                        *open = true;
                    }
                }
                (None, true) => {
                    shared.desk().ports.retain(|(n, _)| n != name);
                    *open = false;
                }
                _ => {}
            }
        }
    }

    /// Give a new engine the other end.
    pub fn rewire(&mut self, cell: &EngineCell) {
        let Some((shared, _)) = &self.running else { return };
        let (tx, rx) = RingBuffer::new(ROOM);
        cell.take().set_midi_output(Some(tx), !self.clocks.is_empty());
        let mut desk = shared.desk();
        desk.waiting.clear();
        desk.hush(|_| true);
        desk.rx = Some(rx);
    }

    /// Now and then: `lead` is how long it takes a sample to be heard.
    pub fn tend(&mut self, lead: Duration) {
        self.lead = lead.as_micros() as u32;
        if self.stale() && self.asked.take() {
            self.look();
        }
        let Some((shared, _)) = &self.running else { return };
        shared.lead.store(self.lead, Ordering::Relaxed);
        if !self.wanted.is_empty() && self.checked.is_none_or(|at| at.elapsed() > AGAIN) {
            self.open();
        }
    }

    /// Everything off on everything, for a note that hangs whatever is said.
    pub fn panic(&mut self) {
        let Some((shared, _)) = &self.running else { return };
        let mut desk = shared.desk();
        desk.waiting.clear();
        desk.hush(|_| true);
        let played: Vec<String> = desk.routes.values().cloned().collect();
        for (_, port) in desk.ports.iter_mut().filter(|(n, _)| played.contains(n)) {
            for channel in 0..16 {
                // Pedal up, sound off, notes off.
                for controller in [64, 120, 123] {
                    port.send(&[0xB0 | channel, controller, 0]);
                }
            }
        }
    }
}

impl Drop for Outside {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Outside {
    /// End the thread, and with it whatever sounds.
    fn stop(&mut self) {
        if let Some((shared, thread)) = self.running.take() {
            shared.desk().done = true;
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn send(shared: &Shared) {
    let began = Instant::now();
    loop {
        let wait = {
            let mut desk = shared.desk();
            if desk.done {
                desk.hush(|_| true);
                if !desk.clocks.is_empty() {
                    let (at, turn, data) = (0, 0, [0xFC, 0, 0]);
                    desk.out(&Due { at, turn, to: None, data, len: 1 });
                }
                return;
            }
            desk.work(began.elapsed().as_micros() as i64, shared.lead.load(Ordering::Relaxed))
        };
        thread::park_timeout(wait.min(LOOK));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ear(Arc<Mutex<Vec<Vec<u8>>>>);

    impl Out for Ear {
        fn send(&mut self, message: &[u8]) {
            self.0.lock().unwrap().push(message.to_vec());
        }
    }

    #[test]
    fn a_message_waits_until_its_sound_is_heard() {
        let (mut tx, rx) = RingBuffer::new(8);
        let heard = Arc::new(Mutex::new(Vec::new()));
        let mut desk = Desk { rx: Some(rx), ..Desk::default() };
        desk.routes.insert(1, "Synth".into());
        desk.plug("Synth", Box::new(Ear(heard.clone())));
        let from = From::Instrument(1);
        let said = |ahead: u32, key| {
            let at = applause_midi::stamp(u64::from(clock().wrapping_add(ahead)));
            Sent { from, at, data: [0x90, key, 1], len: 3 }
        };
        // Out of order, as what has an offset of its own is.
        tx.push(said(40_000, 2)).unwrap();
        tx.push(said(20_000, 1)).unwrap();
        // Ten milliseconds from being asked for to being heard.
        let wait = desk.work(1_000_000, 10_000);
        assert!(wait > Duration::from_millis(20) && wait <= Duration::from_millis(30), "{wait:?}");
        desk.work(1_031_000, 10_000);
        assert_eq!(*heard.lock().unwrap(), [[0x90, 1, 1]]);
        desk.work(1_051_000, 10_000);
        assert_eq!(heard.lock().unwrap().len(), 2);
        desk.hush(|_| true);
        assert_eq!(heard.lock().unwrap()[2..], [[0x80, 1, 64], [0x80, 2, 64]]);
    }

    #[test]
    fn a_port_is_itself_whatever_number_it_has() {
        assert!(same_port("TR-8S 30:0", "TR-8S 28:0") && !same_port("TR-8S 30:0", "TR-6S 30:0"));
    }
}
