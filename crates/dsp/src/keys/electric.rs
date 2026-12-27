//! **The electric piano**: tines, reeds or strings that are struck, and the
//! pickups beside them. Worked out, not recorded.
//!
//! | | |
//! |---|---|
//! | [`make`] | how each key is built: what swings, for how long, and what strikes it |
//! | [`bank`] | the swinging itself, eight ways at once |
//! | [`key`] | one key: a blow, a damper, and what goes on ringing |
//! | [`pickup`] | what a magnet or a plate makes of it, which is where the bark is |
//! | [`noises`] | the key's bed and the damper's felt |
//! | [`chain`] | the preamp, the tremolo, an effect and an amplifier |
//! | [`params`] | the parameters |
//! | [`presets`] | where they stand |
//!
//! There are as many keys as there are notes and each has a tine of its own, so
//! no note is ever taken for another, and a key struck again under the pedal
//! adds to what it is still doing. The instrument has no one-voice mode and no
//! glide, as it has none.
//!
//! The pickups are not straight, so everything up to them is worked out at
//! about 190 thousand samples a second. What is looked at now and then (a
//! damper, a bend, a knob on its way) is looked at every [`TICK`] samples of the
//! instrument's own time and not of a block's, which is why the size of the
//! blocks does not change a bit of it. The amplifier is the exception: it is the
//! guitars', which look at their supply from where a block begins.

pub mod bank;
pub mod chain;
pub mod key;
pub mod make;
pub mod noises;
pub mod params;
pub mod pickup;
pub mod presets;

use std::sync::Arc;

use applause_plugin::{NoteEvent, NoteExpr, ParamInfo, Plugin, PluginKind, Watch};

use self::chain::{Chain, Coil};
use self::key::{Key, Now};
use self::noises::Noises;
use self::params::{param as p, TABLE};
use self::pickup::{Field, Kind};
use super::half;
use super::knobs::Values;
use crate::effects::common::{Glide, Pace};
use crate::parts::wide::Path;
use crate::shelf::Preset;

/// How often what does not have to be done for every sample is done.
pub const TICK: usize = 16;

/// What an editor is told, in order.
pub mod watch {
    /// How many keys are ringing.
    pub const COUNT: usize = 0;
    /// The key struck last that still rings; where it is on its way round, in
    /// turns; how far it swings, and the ways it swings in pieces, in mm at the
    /// middle of the keyboard; and how hard it was struck.
    pub const KEY: usize = 1;
    pub const TURN: usize = 2;
    pub const SWING: usize = 3;
    pub const PIECES: usize = 4;
    pub const HARD: usize = 5;
    /// How loud the tremolo has either side.
    pub const LEFT: usize = 6;
    pub const RIGHT: usize = 7;
    /// Whether the damper is off that last key.
    pub const FREE: usize = 8;
    /// Keys that ring, each with how far it swings: the furthest so many.
    pub const KEYS: usize = 9;
    pub const SHOWN: usize = 16;
    pub const WIDTH: usize = KEYS + 2 * SHOWN;
}

/// How often the editor is told, in ticks.
const TELL_EVERY: u32 = 48;

pub struct ElectricPiano {
    values: Values,
    rate: f32,
    /// The quickest way this machine has to do several at once.
    path: Path,
    keys: Vec<Key>,
    /// Which of them ring.
    ringing: [u8; 128],
    count: usize,
    newest: u8,
    coils: Vec<Coil>,
    fields: [Field; 3],
    /// How much of each changes a sample of the high rate, while it is moved.
    moves: Option<[Field; 3]>,
    position: Glide,
    distance: Glide,
    noises: Noises,
    chain: Chain,
    pace: Pace,
    /// Something the chain is set from has changed.
    stale: bool,
    pedal: bool,
    wheel: f32,
    bend: f32,
    /// Samples since it woke: what is done now and then is done by this, so
    /// that a passage is the same wherever a song is started.
    clock: u64,
    awake: bool,
    /// Ticks with nothing to hear.
    quiet: u32,
    peak: f32,
    watch: Arc<Watch>,
    since: u32,
}

impl Default for ElectricPiano {
    fn default() -> Self {
        Self::new()
    }
}

impl ElectricPiano {
    pub fn new() -> Self {
        let values = Values::new(&TABLE);
        let rate = 48_000.0;
        let mut piano = ElectricPiano {
            rate,
            path: Path::best(),
            keys: Vec::new(),
            ringing: [0; 128],
            count: 0,
            newest: 60,
            coils: Vec::new(),
            fields: [Field::new(Kind::Tine, 0.0, 1.0); 3],
            moves: None,
            position: Glide::at(values.part(p::POSITION)),
            distance: Glide::at(values.get(p::DISTANCE)),
            noises: Noises::new(rate),
            chain: Chain::new(rate),
            pace: Pace::default(),
            stale: true,
            pedal: false,
            wheel: 0.0,
            bend: 0.0,
            clock: 0,
            awake: false,
            quiet: 0,
            peak: 0.0,
            watch: Watch::new(watch::WIDTH),
            since: 0,
            values,
        };
        piano.build(rate);
        piano
    }

    fn build(&mut self, rate: f32) {
        self.rate = rate;
        let times = half::times(rate);
        self.coils = Kind::ALL
            .into_iter()
            // A string has more ways to swing and a straighter pickup: it is
            // worked out at half the rate the others are.
            .map(|kind| match kind {
                Kind::String => Coil::new(kind, times.div_ceil(2), rate),
                _ => Coil::new(kind, times, rate),
            })
            .collect();
        self.keys = (0..128u8)
            .map(|key| Key::new(key, &self.values, self.fine(0)))
            .collect();
        self.noises = Noises::new(rate);
        self.chain = Chain::new(rate);
    }

    /// How many samples a second kind `k` is worked out at.
    fn fine(&self, k: usize) -> f64 {
        f64::from(self.rate) * self.coils[k].times() as f64
    }

    /// Without what only some processors have: for a test of the two.
    pub fn plainly(&mut self) {
        self.path = Path::Plain;
    }

    /// How many keys are ringing.
    pub fn sounding(&self) -> usize {
        self.count
    }

    fn sort(&self) -> usize {
        self.values.pick(p::KIND).min(2)
    }

    /// How fast a hammer comes for a key struck so hard.
    fn speed(&self, velocity: f32) -> f32 {
        let bent = 1.25 * (-1.2 * self.values.part(p::CURVE)).exp2();
        let struck = 0.02 + 0.98 * velocity.powf(bent);
        0.6 + self.values.part(p::DYNAMICS) * (struck - 0.6)
    }

    /// How many times its own pitch a key is at that has been told `tune`.
    fn bent(&self, tune: f32) -> f64 {
        let semis = self.bend * self.values.get(p::BEND) + tune;
        match semis == 0.0 {
            true => 1.0,
            false => (f64::from(semis) / 12.0).exp2(),
        }
    }

    fn wake(&mut self) {
        if self.awake {
            return;
        }
        (self.awake, self.quiet, self.clock) = (true, 0, 0);
        self.noises.clear();
        self.position.arrive();
        self.distance.arrive();
        self.refresh();
        // Everything it starts from, in the middle of a tick as at the start of
        // one.
        self.chain.clear();
        self.place();
        self.chain.tick();
    }

    fn refresh(&mut self) {
        if std::mem::take(&mut self.stale) {
            let over = if self.awake { self.pace.over() } else { 0 };
            self.chain.set(&self.values, over);
        }
    }

    fn note_on(&mut self, key: u8, velocity: f32) {
        self.wake();
        let key = key.min(127);
        let (speed, sort) = (self.speed(velocity), self.sort());
        let (bend, fine) = (self.bent(0.0), self.fine(sort));
        let k = &mut self.keys[usize::from(key)];
        k.tune = 0.0;
        if !k.rings {
            self.ringing[self.count] = key;
            self.count += 1;
        }
        k.hit(&self.values, speed, bend, fine);
        self.newest = key;
        let knock = self.values.part(p::KNOCK);
        self.noises.down(key, speed, knock);
    }

    fn note_off(&mut self, key: u8) {
        let k = &mut self.keys[usize::from(key.min(127))];
        if !k.down {
            return;
        }
        k.down = false;
        if !self.pedal {
            self.damp(key.min(127), true);
        }
    }

    /// The damper of a key comes down.
    fn damp(&mut self, key: u8, heard: bool) {
        let fine = self.coils[self.keys[usize::from(key)].kind() as usize].times();
        let fine = f64::from(self.rate) * fine as f64;
        let much = self.values.part(p::DAMPER);
        let k = &mut self.keys[usize::from(key)];
        k.damp(true, much, fine);
        if heard && self.awake {
            self.noises.up(key, much);
        }
    }

    fn pedal_up(&mut self) {
        self.pedal = false;
        let mut heard = 3;
        for at in 0..self.count {
            let key = self.ringing[at];
            if !self.keys[usize::from(key)].down {
                self.damp(key, heard > 0);
                heard -= i32::from(heard > 0);
            }
        }
    }

    fn event(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::On {
                pitch, velocity, ..
            } if velocity > 0.0 => self.note_on(pitch, velocity.min(1.0)),
            NoteEvent::On { pitch, .. } | NoteEvent::Off { pitch, .. } => self.note_off(pitch),
            NoteEvent::Cc {
                controller, value, ..
            } => match controller {
                1 => {
                    self.wheel = f32::from(value) / 127.0;
                    self.stale = true;
                }
                64 if value >= 64 => self.pedal = true,
                64 => self.pedal_up(),
                120 | 123 => self.all_notes_off(),
                _ => {}
            },
            NoteEvent::PitchBend { value, .. } => {
                self.bend = (f32::from(value) / 8192.0).clamp(-1.0, 1.0);
            }
            NoteEvent::Expression {
                pitch,
                which: NoteExpr::Tuning,
                value,
                ..
            } if value.is_finite() => {
                self.keys[usize::from(pitch.min(127))].tune = value.clamp(-48.0, 48.0);
            }
            _ => {}
        }
    }

    /// Where the pickups are, and where they are going to be at the end of the
    /// tick.
    fn place(&mut self) {
        let from = (self.position.now(), self.distance.now());
        let to = (
            self.position.skip(TICK as u32),
            self.distance.skip(TICK as u32),
        );
        let at = |(position, distance): (f32, f32)| {
            Kind::ALL.map(|kind| Field::new(kind, position, distance))
        };
        self.fields = at(from);
        self.moves = (from != to).then(|| {
            let to = at(to);
            std::array::from_fn(|k| {
                let (a, b) = (self.fields[k], to[k]);
                let by = 1.0 / (TICK * self.coils[k].times()) as f32;
                Field {
                    aside: (b.aside - a.aside) * by,
                    wide: (b.wide - a.wide) * by,
                    gain: (b.gain - a.gain) * by,
                }
            })
        });
    }

    /// What is done every [`TICK`] samples, before them.
    fn tick(&mut self) {
        let ticks = self.clock / TICK as u64;
        self.refresh();
        if self.moves.is_some() || !self.position.still() || !self.distance.still() {
            self.place();
            let position = self.position.now();
            for &key in &self.ringing[..self.count] {
                let k = &mut self.keys[usize::from(key)];
                if k.kind() == Kind::String {
                    k.listen(position);
                }
            }
        }
        self.chain.tick();
        let sort = self.sort();
        // Those that are to be built again, one at a time: a string has a
        // hundred ways to swing.
        let waits = (0..self.count).find(|&at| self.keys[usize::from(self.ringing[at])].stale);
        if let Some(at) = waits {
            let fine = self.fine(sort);
            let k = &mut self.keys[usize::from(self.ringing[at])];
            match k.kind() as usize == sort {
                true => k.build(&self.values, fine),
                // What was struck as something else stays that till it is over.
                false => k.stale = false,
            }
        }
        let bends = ticks.is_multiple_of(4);
        let mut at = 0;
        while at < self.count {
            let key = usize::from(self.ringing[at]);
            if bends {
                let bend = self.bent(self.keys[key].tune);
                let fine = self.fine(self.keys[key].kind() as usize);
                self.keys[key].bend(bend, fine);
            }
            self.keys[key].look();
            if self.keys[key].rings {
                at += 1;
            } else {
                self.count -= 1;
                self.ringing[at] = self.ringing[self.count];
            }
        }
        if ticks.is_multiple_of(8) {
            self.chain.settle();
            self.coils.iter_mut().for_each(Coil::settle);
        }
        // Rest, a quarter of a second after the last there was to hear.
        const NOTHING: f32 = 2e-6;
        let silent = self.count == 0 && !self.noises.rings() && self.peak < NOTHING;
        self.peak = 0.0;
        self.quiet = if silent { self.quiet + 1 } else { 0 };
        if self.quiet as f32 * TICK as f32 > 0.25 * self.rate {
            self.awake = false;
            self.coils.iter_mut().for_each(Coil::clear);
        }
    }

    /// At most to the end of the tick.
    fn play(&mut self, l: &mut [f32], r: &mut [f32]) {
        let (n, into) = (l.len(), (self.clock % TICK as u64) as usize);
        let mut any = [false; 3];
        for &key in &self.ringing[..self.count] {
            let k = &mut self.keys[usize::from(key)];
            let sort = k.kind() as usize;
            let coil = &mut self.coils[sort];
            let times = coil.times();
            let mut now = Now {
                rate: self.rate * times as f32,
                field: self.fields[sort],
                by: self.moves.map(|m| m[sort]),
                path: self.path,
            };
            if let Some(by) = now.by {
                let gone = (into * times) as f32;
                now.field.aside += by.aside * gone;
                now.field.wide += by.wide * gone;
                now.field.gain += by.gain * gone;
            }
            k.play(&now, &mut coil.fine[..n * times]);
            any[sort] = true;
        }
        for (coil, any) in self.coils.iter_mut().zip(any) {
            coil.out(l, any);
        }
        self.noises.play(l);
        self.chain.run(&self.values, l, r);
        for x in l.iter().chain(r.iter()) {
            self.peak = self.peak.max(x.abs());
        }
    }

    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let mut at = 0;
        while at < l.len() {
            let into = (self.clock % TICK as u64) as usize;
            if self.awake && into == 0 {
                self.tick();
            }
            if !self.awake {
                // `l` and `r` are nothing already.
                return;
            }
            let n = (TICK - into).min(l.len() - at);
            self.play(&mut l[at..at + n], &mut r[at..at + n]);
            self.clock += n as u64;
            at += n;
        }
    }

    fn tell(&mut self, n: usize) {
        self.since += n as u32;
        if !self.watch.on() || self.since < TELL_EVERY * TICK as u32 {
            return;
        }
        self.since = 0;
        let mut row = [0.0f32; watch::WIDTH];
        row[watch::COUNT] = self.count as f32;
        let last = &self.keys[usize::from(self.newest)];
        row[watch::KEY] = f32::from(self.newest);
        if last.rings {
            (row[watch::TURN], row[watch::PIECES]) = last.turning();
            row[watch::SWING] = last.swing;
            row[watch::HARD] = last.hard;
            row[watch::FREE] = f32::from(!last.damped());
        }
        let sides = if self.awake {
            self.chain.sides
        } else {
            [1.0; 2]
        };
        [row[watch::LEFT], row[watch::RIGHT]] = sides;
        // The furthest of them, by putting each where it belongs.
        let shown = &mut row[watch::KEYS..];
        for &key in &self.ringing[..self.count] {
            let mut one = [f32::from(key), self.keys[usize::from(key)].swing];
            for two in shown.as_chunks_mut::<2>().0 {
                if one[1] > two[1] {
                    std::mem::swap(two, &mut one);
                }
            }
        }
        self.watch.tell(&row);
    }

    fn put(&mut self, id: u32, value: f32) {
        if !self.values.set(id, value) {
            return;
        }
        // Not so soon that a jump of it is a click.
        let least = (0.02 * self.rate) as u32;
        let over = if self.awake {
            self.pace.over().max(least)
        } else {
            0
        };
        match id {
            p::POSITION => self.position.go(self.values.part(id), over),
            p::DISTANCE => self.distance.go(self.values.get(id), over),
            _ => {}
        }
        let built = [
            p::TUNE,
            p::STRETCH,
            p::AGE,
            p::DECAY,
            p::BELL,
            p::BAR,
            p::RELEASE,
            p::PICKUPS,
        ];
        if built.contains(&id) {
            for &key in &self.ringing[..self.count] {
                self.keys[usize::from(key)].stale = true;
            }
        }
        self.stale = true;
    }
}

impl Plugin for ElectricPiano {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }

    fn name(&self) -> &str {
        "Electric Piano"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        let rate = sample_rate.clamp(8_000.0, 384_000.0);
        if rate != self.rate {
            self.build(rate);
        }
        self.keys.iter_mut().for_each(Key::stop);
        (self.count, self.clock, self.newest) = (0, 0, 60);
        self.coils.iter_mut().for_each(Coil::clear);
        self.noises = Noises::new(rate);
        (self.pedal, self.wheel, self.bend) = (false, 0.0, 0.0);
        (self.awake, self.quiet, self.peak, self.since) = (false, 0, 0.0, 0);
        self.position.arrive();
        self.distance.arrive();
        self.place();
        self.pace.prepare(rate);
        self.stale = true;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        l.fill(0.0);
        r.fill(0.0);
        let n = l.len().min(r.len());
        let mut at = 0;
        for e in notes {
            let f = (e.frame() as usize).min(n);
            if f > at {
                self.render(&mut l[at..f], &mut r[at..f]);
                at = f;
            }
            self.event(e);
        }
        if at < n {
            self.render(&mut l[at..n], &mut r[at..n]);
        }
        self.pace.begun();
        self.tell(n);
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.values.infos()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.put(id, value);
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn all_notes_off(&mut self) {
        self.pedal = false;
        for at in 0..self.count {
            let key = self.ringing[at];
            self.keys[usize::from(key)].down = false;
            self.damp(key, at < 2);
        }
    }
}

pub fn make() -> Box<dyn Plugin> {
    Box::new(ElectricPiano::new())
}

/// What it comes with.
pub fn presets() -> &'static [Preset] {
    &presets::PRESETS
}
