//! **Mixers with motor faders** on cables: the boxes that are plugged in, what is done on them
//! and what they are told ([`applause_midi::desk`]).
//!
//! They are a client's and not a project's. What a fader is for is
//! [`applause-edit`](https://docs.rs/applause-edit)'s to say; here a message comes in and one
//! goes out. A box that is not there is looked for now and then, and one that is back is told
//! everything again.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use applause_io::midi::{self, Out};
pub use applause_midi::desk;
use applause_midi::desk::{Face, Told};

use crate::outside::same_port;

/// How often a box that is missing is looked for, and one that is there is made sure of.
const AGAIN: Duration = Duration::from_secs(2);
/// Messages that wait to be looked at. More than this, and nobody is looking.
const ROOM: usize = 4096;

/// Where messages from a box wait.
pub type Inbox = Arc<Mutex<Vec<[u8; 3]>>>;

/// Where boxes come from: the machine, or a test.
pub trait Cables {
    /// The names there are.
    fn list(&self) -> Vec<String>;
    /// Have what comes from the box called `name` put into `inbox`, and something to answer
    /// it with. It is unplugged when that is dropped.
    fn plug(&self, name: &str, inbox: Inbox) -> Option<Box<dyn Cable>>;
}

pub trait Cable {
    fn send(&mut self, message: &[u8]);
}

/// The ones there are.
struct Plugged;

struct Both {
    _heard: midi::MidiConnection,
    /// Nothing, for a box that is only listened to.
    told: Option<Box<dyn Out>>,
}

impl Cable for Both {
    fn send(&mut self, message: &[u8]) {
        if let Some(told) = &mut self.told {
            told.send(message);
        }
    }
}

impl Cables for Plugged {
    fn list(&self) -> Vec<String> {
        midi::list_input_ports()
    }

    fn plug(&self, name: &str, inbox: Inbox) -> Option<Box<dyn Cable>> {
        let sink: midi::Sink = Box::new(move |raw| {
            if let Ok(mut inbox) = inbox.lock() {
                if inbox.len() < ROOM {
                    inbox.push(raw.data);
                }
            }
        });
        let (heard, _) = midi::open_input_port_with(name, sink).ok()?;
        let outs = midi::list_output_ports();
        let out = outs.iter().find(|o| *o == name).or_else(|| outs.iter().find(|o| same_port(o, name)));
        let told = out.and_then(|o| midi::open_output_port(o).ok());
        Some(Box::new(Both { _heard: heard, told }))
    }
}

/// One box: eight strips.
struct Unit {
    name: String,
    /// The name it was found under.
    as_: Option<String>,
    cable: Option<Box<dyn Cable>>,
    inbox: Inbox,
    told: Told,
}

/// All of them, side by side.
pub struct Surfaces {
    from: Box<dyn Cables>,
    units: Vec<Unit>,
    looked: Option<Instant>,
}

impl Default for Surfaces {
    fn default() -> Self {
        Self { from: Box::new(Plugged), units: Vec::new(), looked: None }
    }
}

impl Surfaces {
    /// Have these boxes instead of the machine's.
    pub fn pretend(&mut self, from: Box<dyn Cables>) {
        self.from = from;
        self.looked = None;
    }

    /// Use the boxes of these names, from the left.
    pub fn set(&mut self, names: &[String]) {
        if self.units.iter().map(|u| &u.name).eq(names) {
            return;
        }
        for name in names {
            if !self.units.iter().any(|u| u.name == *name) {
                self.units.push(Unit {
                    name: name.clone(),
                    as_: None,
                    cable: None,
                    inbox: Inbox::default(),
                    told: Told::default(),
                });
            }
        }
        for unit in self.units.iter_mut().filter(|u| !names.contains(&u.name)) {
            unit.go_dark();
        }
        self.units.retain(|u| names.contains(&u.name));
        self.units.sort_by_key(|u| names.iter().position(|n| *n == u.name));
        self.looked = None;
    }

    /// How many boxes there are to be, plugged in or not.
    pub fn len(&self) -> usize {
        self.units.len()
    }

    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }

    /// Whether any is plugged in.
    pub fn any(&self) -> bool {
        self.units.iter().any(|u| u.cable.is_some())
    }

    /// Whether the one of this name is plugged in.
    pub fn is_there(&self, name: &str) -> bool {
        self.units.iter().any(|u| u.cable.is_some() && same_port(&u.name, name))
    }

    /// Whether there is anything to hear, or it is time to look for the boxes again.
    pub fn stirs(&self) -> bool {
        self.due() || self.units.iter().any(|u| u.inbox.lock().is_ok_and(|i| !i.is_empty()))
    }

    fn due(&self) -> bool {
        !self.units.is_empty() && self.looked.is_none_or(|at| at.elapsed() >= AGAIN)
    }

    /// Plug in what is there and not plugged in, and let go of what is gone. Costs nothing but
    /// every now and then. Returns whether a box has come or gone.
    pub fn tend(&mut self) -> bool {
        if !self.due() {
            return false;
        }
        self.looked = Some(Instant::now());
        let there = self.from.list();
        let mut taken: Vec<String> = Vec::new();
        let mut changed = false;
        for unit in &mut self.units {
            if let Some(as_) = &unit.as_ {
                if there.contains(as_) {
                    taken.push(as_.clone());
                    continue;
                }
                unit.cable = None;
                unit.as_ = None;
                changed = true;
            }
        }
        for unit in self.units.iter_mut().filter(|u| u.cable.is_none()) {
            // Under its own name first: two of one kind have only the numbers to tell them
            // apart.
            let free = || there.iter().filter(|n| !taken.contains(n));
            let found = free().find(|n| **n == unit.name).or_else(|| free().find(|n| same_port(n, &unit.name)));
            let Some(found) = found.cloned() else { continue };
            if let Some(cable) = self.from.plug(&found, Arc::clone(&unit.inbox)) {
                unit.cable = Some(cable);
                unit.told = Told::default();
                taken.push(found.clone());
                unit.as_ = Some(found);
                changed = true;
            }
        }
        changed
    }

    /// What was done on them since this was last asked, and on which.
    pub fn take(&mut self) -> Vec<(usize, [u8; 3])> {
        let mut all = Vec::new();
        for (k, unit) in self.units.iter().enumerate() {
            if let Ok(mut inbox) = unit.inbox.lock() {
                all.extend(inbox.drain(..).map(|m| (k, m)));
            }
        }
        all
    }

    /// Have `face` on the box at `unit`, but for the faders that are held.
    pub fn show(&mut self, unit: usize, face: &Face, held: u16) {
        let Some(unit) = self.units.get_mut(unit) else { return };
        if let Some(cable) = &mut unit.cable {
            unit.told.say(face, held, |m| cable.send(m));
        }
    }

    /// Say one thing to the box at `unit`, such as how loud a strip is.
    pub fn say(&mut self, unit: usize, message: &[u8]) {
        if let Some(cable) = self.units.get_mut(unit).and_then(|u| u.cable.as_mut()) {
            cable.send(message);
        }
    }
}

impl Unit {
    /// Nothing on it, and every fader down.
    fn go_dark(&mut self) {
        if let Some(cable) = &mut self.cable {
            self.told.say(&Face::default(), 0, |m| cable.send(m));
        }
    }
}

impl Drop for Surfaces {
    fn drop(&mut self) {
        self.units.iter_mut().for_each(Unit::go_dark);
    }
}
