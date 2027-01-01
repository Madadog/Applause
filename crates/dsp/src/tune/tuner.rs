//! **The pitch corrector itself**: what it hears, what it makes of it, and when.
//!
//! Everything happens once a hop, five milliseconds or so, counted from when it
//! was prepared and not from where a block begins; so the block makes no
//! difference. At each, the pitch *at a moment a little ago* is measured with as
//! much sound after it as before; it is decided where that is to go; and a
//! piece of the new voice, two hops long, is laid over the last one. What comes
//! out is [`Core::late`] behind what went in, and that is the same whatever it
//! is set to, except for "playing live", which is for whoever made it to choose
//! before it plays.

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, Watch};

use super::buzz::{Buzz, Tone, TONES};
use super::choir::Choir;
use super::ear::{Ear, Heard};
use super::frame::{Course, Frame};
use super::hand::{plain, Hand};
use super::panel::Panel;
use super::params::{infos, param, Character, Settings, Unplayed};
use super::plain::Plain;
use super::scale::Held;
use super::singer::{Desk, Path, Singer, Sum, Throat};
use super::slots::Slots;
use super::splice::{Splice, Stretch};
use super::steer::{Aim, Choose, Steer};
use super::tape::Tape;
use crate::effects::common::{Glide, Pace};

/// What is in a reading, one a hop, in order: whether there is a voice; the note
/// that was sung and the one that came of it, with their fractions; the note
/// aimed at; how loud it was, in dB; and what each harmony voice sings. A note
/// that is not there is 0 or less.
pub const WIDTH: usize = 5 + param::VOICES;

/// A hum with every harmonic as strong as the throat lets it be sounds louder
/// than a voice with the same in it.
const ROBOT: f32 = 0.77;
/// Notes that have been told and not come to yet.
const WAITING: usize = 256;

pub struct VocalTune {
    panel: Panel,
    set: Settings,
    /// For mixing and for playing live: they differ in how much they look at,
    /// and which it is, is settled by the time the first block comes.
    cores: Vec<Core>,
    live: bool,
    begun: bool,
    pace: Pace,
    mix: Glide,
    output: Glide,
    watch: Arc<Watch>,
}

impl Default for VocalTune {
    fn default() -> Self {
        Self::new()
    }
}

impl VocalTune {
    pub fn new() -> Self {
        let panel = Panel::new(infos());
        let set = Settings::read(&panel);
        Self {
            panel,
            set,
            cores: Vec::new(),
            live: false,
            begun: false,
            pace: Pace::default(),
            mix: Glide::at(set.mix),
            output: Glide::at(set.output),
            watch: Watch::new(WIDTH),
        }
    }

    fn aim(&mut self) {
        let over = self.pace.over();
        self.mix.go(self.set.mix, over);
        self.output.go(self.set.output, over);
    }
}

/// Samples looked at to either side of a moment, at `rate`: for mixing, and
/// half of that to play live.
pub(super) fn look(rate: f32, live: bool) -> usize {
    let unit = match rate {
        r if r <= 50_000.0 => 1,
        r if r <= 100_000.0 => 2,
        _ => 4,
    };
    if live {
        512 * unit
    } else {
        1024 * unit
    }
}

/// How many readings there are in a second at `rate`, for a picture of them.
pub fn readings(rate: f32, live: bool) -> f32 {
    rate / (look(rate, live) / 4) as f32
}

/// What it is set to where nobody has turned anything.
pub(super) fn standard() -> Settings {
    plain(Settings::read(&Panel::new(infos())))
}

/// `sides`, one or two and as long as each other, sung where `hand` says; as long as it
/// was, and not late.
pub(super) fn render(sides: &[&[f32]], rate: f32, set: &Settings, hand: Hand) -> Vec<Vec<f32>> {
    let long = sides[0].len();
    let mut core = Core::new(rate, look(rate, false));
    core.hand = Some(hand);
    let late = core.late as usize;
    let (mut mix, mut output) = (Glide::at(1.0), Glide::at(1.0));
    let mut out = vec![Vec::with_capacity(long + late + core.hop); sides.len()];
    let (mut l, mut r) = (vec![0.0; core.hop], vec![0.0; core.hop]);
    while out[0].len() < long + late {
        let from = out[0].len();
        for (k, (l, r)) in l.iter_mut().zip(&mut r).enumerate() {
            let of = |s: usize| sides[s].get(from + k).copied().unwrap_or(0.0);
            (*l, *r) = (of(0), of(sides.len().min(2) - 1));
        }
        core.pass(&mut l, &mut r, &mut mix, &mut output);
        core.filled = 0;
        core.moment(set, None);
        for (out, made) in out.iter_mut().zip([&l, &r]) {
            out.extend_from_slice(made);
        }
    }
    for out in &mut out {
        out.drain(..late);
        out.truncate(long);
    }
    out
}

impl Plugin for VocalTune {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Vocal Tune"
    }

    fn prepare(&mut self, rate: f32, _block: usize) {
        let rate = rate.max(8_000.0);
        let make = |live| Core::new(rate, look(rate, live));
        self.cores = vec![make(false), make(true)];
        self.live = self.panel.get(param::LATENCY) >= 0.5;
        self.begun = false;
        self.pace.prepare(rate);
        self.aim();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        let Some(core) = self.cores.get_mut(usize::from(self.live)) else {
            return;
        };
        self.begun = true;
        core.tell(notes);
        let watch = self.watch.on().then_some(&*self.watch);
        let mut at = 0;
        while at < n {
            let len = (n - at).min(core.hop - core.filled);
            let (l, r) = (&mut l[at..at + len], &mut r[at..at + len]);
            core.pass(l, r, &mut self.mix, &mut self.output);
            if core.filled == core.hop {
                core.filled = 0;
                core.moment(&self.set, watch);
            }
            at += len;
        }
        self.pace.begun();
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.panel.told()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        if !self.panel.put(id, value) {
            return;
        }
        if id == param::LATENCY {
            // What it is late by was told when it was made; after that it stays.
            if !self.begun {
                self.live = self.panel.get(id) >= 0.5;
            }
            return;
        }
        self.set = Settings::read(&self.panel);
        self.aim();
    }

    fn all_notes_off(&mut self) {
        for core in &mut self.cores {
            core.held.clear();
            core.waiting.clear();
        }
    }

    fn hears_notes(&self) -> bool {
        true
    }

    fn settled(&self) -> Option<u32> {
        Some(param::LATENCY)
    }

    fn latency(&self) -> u32 {
        let core = self.cores.get(usize::from(self.live));
        core.map_or(0, |c| c.late as u32)
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }
}

/// How the lead was made the last time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Made {
    #[default]
    Whole,
    Spliced,
}

struct Core {
    rate: f32,
    look: usize,
    hop: usize,
    late: i64,
    /// Samples that have come in, and how many of the hop being filled.
    count: i64,
    filled: usize,
    /// After this there has been nothing but silence.
    sound: i64,
    tapes: [Tape; 2],
    middle: Vec<f32>,
    ear: Ear,
    held: Held,
    last: Held,
    waiting: Vec<(i64, NoteEvent)>,
    choose: Choose,
    steer: Steer,
    path: Path,
    /// The pitch that was heard at the last moment, if there was one.
    was: Option<f64>,
    frame: Frame,
    desk: Desk,
    lead: Singer,
    lead_gain: f32,
    made: Made,
    splice: Splice,
    choir: Choir,
    voice: Plain,
    air: Plain,
    hiss: [Tape; 2],
    seed: u32,
    buzz: Buzz,
    tones: [Tone; TONES],
    slots: Slots,
    /// How much of the robot sings, and does not hiss.
    sings: f32,
    sum: Sum,
    /// Where the voice is to go, where that is not the plugin's to choose, and how far
    /// that was from where it is the last time.
    hand: Option<Hand>,
    off: f32,
}

impl Core {
    fn new(rate: f32, look: usize) -> Self {
        let hop = look / 4;
        let tape = || Tape::new(4 * look);
        Self {
            rate,
            look,
            hop,
            late: (look + hop) as i64,
            count: 0,
            filled: 0,
            sound: i64::MIN / 2,
            tapes: [tape(), tape()],
            middle: vec![0.0; hop],
            ear: Ear::new(rate, look, hop),
            held: Held::default(),
            last: Held::default(),
            waiting: Vec::with_capacity(WAITING),
            choose: Choose::default(),
            steer: Steer::default(),
            path: Path::default(),
            was: None,
            frame: Frame::new(look),
            desk: Desk::new(rate, look, hop),
            lead: Singer::default(),
            lead_gain: 1.0,
            made: Made::Whole,
            splice: Splice::default(),
            choir: Choir::new(rate),
            voice: Plain::new(look),
            air: Plain::new(look),
            hiss: [tape(), tape()],
            seed: 0x2545_f491,
            buzz: Buzz::new(look, hop),
            tones: [Tone::default(); TONES],
            slots: Slots::default(),
            sings: 0.0,
            sum: Sum::new(4 * look),
            hand: None,
            off: 0.0,
        }
    }

    /// Notes to be aimed at, from this block on.
    fn tell(&mut self, notes: &[NoteEvent]) {
        for ev in notes {
            if self.waiting.len() < WAITING {
                self.waiting.push((self.count + i64::from(ev.frame()), *ev));
            }
        }
    }

    /// Have the notes that began by sample `t`.
    fn hold(&mut self, t: i64) {
        let done = self.waiting.iter().take_while(|w| w.0 <= t).count();
        for k in 0..done {
            self.held.take(&self.waiting[k].1);
        }
        self.waiting.drain(..done);
        if !self.held.notes().is_empty() {
            self.last = self.held;
        }
    }

    /// Take in what comes and give out what has become of what came before.
    fn pass(&mut self, l: &mut [f32], r: &mut [f32], mix: &mut Glide, output: &mut Glide) {
        let n = l.len();
        for x in l.iter_mut().chain(r.iter_mut()) {
            // One sample that is not a number would be in all that follows.
            *x = if x.is_finite() {
                x.clamp(-64.0, 64.0)
            } else {
                0.0
            };
        }
        for (tape, x) in self.tapes.iter_mut().zip([&*l, &*r]) {
            tape.write(self.count, x);
        }
        let middle = &mut self.middle[..n];
        for (k, m) in middle.iter_mut().enumerate() {
            *m = 0.5 * (l[k] + r[k]);
            if l[k] != 0.0 || r[k] != 0.0 {
                self.sound = self.count + k as i64;
            }
        }
        self.ear.hear(self.count, middle);
        let from = self.count - self.late;
        let dry = [0, 1].map(|s| self.tapes[s].piece(from, n));
        for k in 0..n {
            let wet = self.sum.take(from + k as i64);
            let (mix, output) = (mix.next(), output.next());
            let of = |s: usize| (dry[s][k] + (wet[s] - dry[s][k]) * mix) * output;
            (l[k], r[k]) = match mix == 1.0 {
                true => (wet[0] * output, wet[1] * output),
                false => (of(0), of(1)),
            };
        }
        self.count += n as i64;
        self.filled += n;
    }

    fn note(&self, set: &Settings, hz: f32) -> f32 {
        69.0 + 12.0 * (hz / set.reference).log2()
    }

    /// Cycles a sample for a note.
    fn pace(&self, set: &Settings, note: f32) -> f64 {
        let hz = set.reference * 2f32.powf((note - 69.0) / 12.0);
        f64::from(hz.clamp(20.0, (0.4 * self.rate).min(5_000.0)) / self.rate)
    }

    /// What is to be done about a voice at `note`, `dt` after it was last asked.
    fn meant(&mut self, set: &Settings, note: f32, dt: f32) -> (Aim, Option<i32>) {
        let held = match self.held.notes().is_empty() {
            false => Some(self.held),
            true if set.unplayed == Unplayed::Last => {
                Some(self.last).filter(|h| !h.notes().is_empty())
            }
            true => None,
        };
        if set.played {
            if let Some(held) = held {
                let all = |n: i32| match set.any_octave {
                    true => held.notes().iter().any(|h| (i32::from(*h) - n) % 12 == 0),
                    false => held.notes().iter().any(|h| i32::from(*h) == n),
                };
                let near = held.nearest(note, set.any_octave);
                let meant = self.choose.take(note, near, all, dt);
                let aim = meant.map_or(Aim::Leave, |n| Aim::To(n as f32 + held.bend));
                return (aim, meant);
            }
            if set.unplayed != Unplayed::Scale {
                return (Aim::Leave, None);
            }
        }
        let near = set.notes.nearest(note);
        let meant = self.choose.take(note, near, |n| set.notes.has(n), dt);
        match meant {
            Some(n) if !set.notes.leaves(n) => (Aim::To(n as f32), meant),
            _ => (Aim::Leave, None),
        }
    }

    /// One hop on: hear, decide, and lay down another piece.
    fn moment(&mut self, set: &Settings, watch: Option<&Watch>) {
        let t = self.count - self.look as i64;
        if self.count - self.sound > 2 * self.late {
            self.rest(t);
            if let Some(watch) = watch {
                let mut none = [0.0; WIDTH];
                none[4] = -120.0;
                watch.tell(&none);
            }
            return;
        }
        self.ear.set_range(set.range[0], set.range[1]);
        let heard = self.ear.listen(t);
        let dt = self.hop as f32 / self.rate;
        if heard.voiced {
            if self.was.is_none() {
                self.steer.rest();
                self.choose.rest();
                self.hold(t);
                self.path.now = self.steered(set, heard.hz[1], t, dt);
                self.path.before = self.path.now;
            } else {
                self.path.before = self.path.now;
                self.path.now = self.path.after;
            }
            self.hold(t + self.hop as i64);
            self.path.after = self.steered(set, heard.hz[3], t + self.hop as i64, dt);
        } else {
            self.hold(t + self.hop as i64);
        }
        self.sing(set, &heard, t, dt);
        if let Some(watch) = watch {
            self.report(set, &heard, watch);
        }
        self.was = heard.voiced.then(|| f64::from(heard.hz[1] / self.rate));
    }

    /// Where a voice at `hz` is to go, in cycles a sample.
    fn steered(&mut self, set: &Settings, hz: f32, t: i64, dt: f32) -> f64 {
        let note = self.note(set, hz);
        if let Some(hand) = &mut self.hand {
            self.off = hand.off(t, note);
            return self.pace(set, note + self.off);
        }
        let (aim, meant) = self.meant(set, note, dt);
        let to = self.steer.go(note, aim, &set.manner, dt);
        self.choir.follow(set, to, meant, &self.held, dt);
        self.pace(set, to + set.transpose)
    }

    /// Nothing has come for a while, and nothing is left to go.
    fn rest(&mut self, t: i64) {
        self.hold(t + self.hop as i64);
        self.was = None;
        self.frame.lost();
        self.lead.stop();
        self.choir.stop();
        self.splice.stop();
        self.sings = 0.0;
        self.made = Made::Whole;
        self.tones = [Tone::default(); TONES];
    }

    fn sing(&mut self, set: &Settings, heard: &Heard, t: i64, dt: f32) {
        let robot = set.character == Character::Robot;
        let splices =
            set.character == Character::Early && set.throat.follows && set.throat.is_own();
        let choir = set.harmony.iter().any(|h| h.gain != [0.0; 2]) && !self.choir.is_silent(set);
        // Its harmonics are asked for by everything but the splicing.
        let framed = heard.voiced && (!splices || choir || set.breath > 0.0);
        if framed {
            self.take_apart(set, heard, t);
        } else {
            self.frame.lost();
        }
        let gain = [self.lead_gain; 2];
        let to = [set.lead; 2];
        self.lead_gain = set.lead;

        let now = if splices { Made::Spliced } else { Made::Whole };
        if splices || self.made == Made::Spliced {
            self.cut(
                heard,
                [gain, to],
                [self.made, now].map(|m| m == Made::Spliced),
                t,
            );
        } else {
            self.splice.stop();
        }
        self.made = now;
        if robot {
            self.recite(set, heard, t, dt);
        } else if !splices {
            self.sings = 0.0;
            self.lead(set, heard, t);
        }
        if set.breath > 0.0 && heard.voiced && !robot {
            self.sigh(set, t);
        }
        if choir && !robot {
            let tapes = [&self.tapes[0], &self.tapes[1]];
            let frame = heard.voiced.then_some(&self.frame);
            self.choir
                .sing(set, &mut self.desk, frame, tapes, t, &mut self.sum);
        } else if !choir {
            self.choir.stop();
        }
    }

    fn take_apart(&mut self, set: &Settings, heard: &Heard, t: i64) {
        let hz = heard.hz.map(|h| f64::from(h / self.rate));
        let hop = self.hop as f64;
        let course = Course {
            f: hz[1],
            grows: (0.5 * (hz[2] - hz[0]) + (hz[3] - hz[0]) / 3.0) / (hop * hz[1]),
        };
        let was = self.was.unwrap_or(hz[1]);
        let since = hop * (was + 4.0 * hz[0] + hz[1]) / 6.0;
        let highest = (self.path.before.max(self.path.now).max(self.path.after))
            .max(self.choir.highest(set.reference, self.rate));
        // Enough for the piece that is read out of it to stay clear of the
        // edges of the window; and for a voice of today's kind, enough to tell
        // its harmonics from its breath.
        let clear = hop * highest / 0.36;
        let want = match set.character {
            Character::Early => clear.max(2.0),
            _ => clear.max(4.0 * hop * hz[1]).max(3.0),
        };
        let tapes = [&self.tapes[0], &self.tapes[1]];
        self.frame.take(tapes, t, course, want, since);
    }

    /// The lead by splicing.
    fn cut(&mut self, heard: &Heard, gain: [[f32; 2]; 2], there: [bool; 2], t: i64) {
        let now = f64::from(heard.hz[1] / self.rate);
        let stretch = Stretch {
            from: t - self.hop as i64,
            had: heard.voiced.then(|| [self.was.unwrap_or(now), now]),
            wants: [self.path.before, self.path.now],
            gain,
            there,
        };
        let tapes = [&self.tapes[0], &self.tapes[1]];
        self.splice.run(&self.desk, tapes, stretch, &mut self.sum);
    }

    /// The lead by putting it together again; where it has no pitch, as it is.
    fn lead(&mut self, set: &Settings, heard: &Heard, t: i64) {
        let gain = [set.lead; 2];
        if heard.voiced {
            // Left as it is it is to *be* as it is, for whoever mixes the two.
            let off = self.off + self.steer.moved_by() + set.transpose;
            // Moved by hand, it only passes through where it was.
            let near = match &self.hand {
                Some(hand) => !hand.holds(t),
                None => off.abs() < 0.02,
            };
            if set.throat == Throat::OWN && near {
                let most = if off == 0.0 {
                    0.05
                } else {
                    0.0008 * self.path.now * self.hop as f64
                };
                self.lead.lean(&self.frame, most);
            }
            let (frame, path) = (&self.frame, self.path);
            self.lead.sing(
                &mut self.desk,
                frame,
                path,
                set.throat,
                gain,
                t,
                &mut self.sum,
            );
            return;
        }
        self.lead.stop();
        let tapes = [&self.tapes[0], &self.tapes[1]];
        if set.throat.is_own() {
            pass_on(&self.desk, tapes, gain, t, &mut self.sum);
        } else {
            self.voice.take(&mut self.desk, tapes, t);
            self.voice.measure(self.rate);
            self.voice.reshape(set.throat, self.rate);
            self.voice.lay(&mut self.desk, gain, t, &mut self.sum);
        }
    }

    /// Another hop of hiss, and it taken apart about sample `t`.
    fn blow(&mut self, t: i64) {
        for tape in &mut self.hiss {
            for x in &mut self.middle {
                self.seed ^= self.seed << 13;
                self.seed ^= self.seed >> 17;
                self.seed ^= self.seed << 5;
                // A third of the square of its height: a density of 1.
                *x = (self.seed as f32 / u32::MAX as f32 - 0.5) * 6f32.sqrt();
            }
            tape.write(t + self.hop as i64, &self.middle);
        }
        let hiss = [&self.hiss[0], &self.hiss[1]];
        self.air.take(&mut self.desk, hiss, t);
    }

    /// Breath, in the shape of the voice and mostly over its middle: beside the
    /// voice, so that the voice can be turned down and leave it.
    fn sigh(&mut self, set: &Settings, t: i64) {
        self.blow(t);
        let by = (self.path.now / self.frame.f) as f32;
        self.voice
            .measure_voice(&self.frame, set.throat, by, self.rate);
        let loud = 1.4 * set.breath;
        // It has more of a top than what the folds make.
        let bright = |hz: f32| rises(hz, 600.0, 2_500.0) * (hz / 1_200.0).clamp(1.0, 4.0);
        self.air
            .wear(&self.voice, self.rate, |hz| loud * bright(hz));
        self.air.lay(&mut self.desk, [1.0; 2], t, &mut self.sum);
    }

    /// The robot: the shape of the voice, on something else.
    fn recite(&mut self, set: &Settings, heard: &Heard, t: i64, dt: f32) {
        self.lead.stop();
        let sings = f32::from(u8::from(heard.voiced));
        self.sings += (sings - self.sings) * (dt / 0.012).min(1.0);
        let whispers = set.carrier == 4;
        if heard.voiced {
            let by = (self.path.now / self.frame.f) as f32;
            self.voice
                .measure_voice(&self.frame, set.throat, by, self.rate);
        } else {
            let tapes = [&self.tapes[0], &self.tapes[1]];
            self.voice.take(&mut self.desk, tapes, t);
            self.voice.measure(self.rate);
            self.voice.bend(set.throat, self.rate);
        }
        if !whispers {
            self.gather(set);
            let square = set.carrier == 2;
            (self.buzz).run(t, &self.tones, set.unison, set.detune, set.width, square);
            // It is drawn up to a hop from now, and looked at two hops to
            // either side: so what it plays is a hop later than what is said.
            let buzz = [&self.buzz.tapes[0], &self.buzz.tapes[1]];
            self.air.take(&mut self.desk, buzz, t - self.hop as i64);
            let (rate, sings) = (self.rate, self.sings.sqrt());
            let colour = |hz: f32| match set.carrier {
                1 => (300.0 / hz.max(300.0)).sqrt() * 1.35,
                3 => (500.0 / hz.max(500.0)) * 1.4,
                _ => 1.0,
            };
            let tones = |hz: f32| sings * Buzz::level(hz, rate) * colour(hz);
            self.air.wear(&self.voice, rate, tones);
            self.air
                .lay(&mut self.desk, [ROBOT * set.lead; 2], t, &mut self.sum);
        }
        if set.hiss > 0.0 || whispers {
            self.blow(t);
            let (hiss, open) = (set.hiss, 1.0 - self.sings);
            let loud = |hz: f32| match whispers {
                true => 1.0,
                // Consonants, and a little of what every voice has at the top.
                false => hiss * open.max(0.35 * rises(hz, 4_000.0, 8_000.0)).sqrt(),
            };
            self.air.wear(&self.voice, self.rate, loud);
            self.air
                .lay(&mut self.desk, [ROBOT * set.lead; 2], t, &mut self.sum);
        }
    }

    /// What the robot is to play: the note the voice is taken to, or every one
    /// that is held; and the harmony.
    fn gather(&mut self, set: &Settings) {
        let mut tones = [Tone::default(); TONES];
        let held = match self.held.notes().is_empty() && set.unplayed == Unplayed::Last {
            true => self.last,
            false => self.held,
        };
        if set.played && !held.notes().is_empty() {
            let tones_were = &self.tones;
            (self.slots).deal(held.notes(), |k| tones_were[k].gain == [0.0; 2]);
            let many = held.notes().len().min(TONES) as f32;
            for (k, to) in tones.iter_mut().enumerate() {
                if let Some(note) = self.slots.note(k) {
                    let note = f32::from(note) + held.bend + set.transpose;
                    to.f = [self.pace(set, note); 2];
                    to.gain = [many.sqrt().recip(); 2];
                }
            }
        } else {
            tones[0] = Tone {
                f: [self.path.now, self.path.after],
                gain: [1.0; 2],
            };
            for k in 0..param::VOICES {
                let gain = set.harmony[k].gain;
                if let Some([a, b]) = self.choir.notes(k).filter(|_| gain != [0.0; 2]) {
                    let f = [a, b].map(|n| self.pace(set, n));
                    tones[1 + k] = Tone { f, gain };
                }
            }
        }
        // One that stops goes on at its pitch while it fades, and one that was
        // already going goes on from where it was.
        for (now, was) in tones.iter_mut().zip(&self.tones) {
            if now.f == [0.0; 2] {
                now.f = [was.f[1]; 2];
            } else if was.gain != [0.0; 2] {
                now.f[0] = was.f[1];
            }
        }
        self.tones = tones;
    }

    fn report(&self, set: &Settings, heard: &Heard, watch: &Watch) {
        let mut told = [0.0; WIDTH];
        told[4] = 20.0 * heard.level.max(1e-6).log10();
        if heard.voiced {
            told[0] = 1.0;
            told[1] = self.note(set, heard.hz[1]);
            told[2] = self.note(set, self.path.now as f32 * self.rate);
            told[3] = self.steer.aim().map_or(0.0, |a| a + set.transpose);
            for (k, to) in told[5..].iter_mut().enumerate() {
                let sung = self
                    .choir
                    .notes(k)
                    .filter(|_| set.harmony[k].gain != [0.0; 2]);
                *to = sung.map_or(0.0, |n| n[0]);
            }
        }
        watch.tell(&told);
    }
}

/// Two hops of the sound as it was, about `t`.
pub(super) fn pass_on(desk: &Desk, tapes: [&Tape; 2], gain: [f32; 2], t: i64, sum: &mut Sum) {
    let from = t - desk.hop as i64;
    let [l, r] = tapes.map(|tape| tape.piece(from, 2 * desk.hop));
    for (k, w) in desk.rise.iter().enumerate() {
        sum.add(from + k as i64, [l[k] * w * gain[0], r[k] * w * gain[1]]);
    }
}

/// From 0 at `from` to 1 at `to`, by the octave.
fn rises(hz: f32, from: f32, to: f32) -> f32 {
    let x = ((hz / from).max(1e-3).ln() / (to / from).ln()).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
