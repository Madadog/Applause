//! **The vocoder**: a synth that says what a voice says.
//!
//! H. Dudley's of 1939: how loud a voice is in each of a row of bands, moment by
//! moment, is how much of the same bands of something else is let through. An
//! effect here is on one track and hears another through its side-chain, so
//! there are two ways round: on the synth's track with the voice as the
//! side-chain, or on the voice's with the synth as the side-chain. And a third
//! with no other track at all, or with one that only has notes: the synth in
//! here.
//!
//! **When.** It keeps nothing back. Since it hears the notes of its side-chain
//! ([`Plugin::hears_notes`]), that track is rendered before it, and the voice is
//! heard in the block it is in; only where the one feeds the other is it a block
//! late. What the voice's own track keeps back is another matter: a corrector of
//! thirty milliseconds there and the voice is that much behind the synth. `wait`
//! keeps this track back as long, and says so, so the rest of the song waits too.
//!
//! **Kinds.** The analogue one has gentle filters, a rectifier that leaves the
//! buzz of the voice in the loudness, parts that are not quite what is written
//! on them, and amplifiers that give a little. The crisp one has filters twice
//! as steep and reads the loudness without a ripple.

mod bank;
pub mod params;
mod presets;

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, Watch};

use self::bank::{eight, put, Filters, Row, Shape, MOST};
pub use self::bank::{hz, place};
use self::params::{param, Layout, Settings, Unplayed, CHORDS};
use super::buzz::{Buzz, Tone, TONES};
use super::panel::Panel;
use super::scale::Held;
use super::slots::Slots;
use crate::effects::common::{biquad_coeffs, Biquad, FilterMode, Glide, Pace};
use crate::effects::level::{exp2, log2};
use crate::parts::wide::{on_path, Eight, Path};
use crate::shelf::Preset;

pub fn make() -> Box<dyn Plugin> {
    Box::new(Vocoder::new())
}

/// What it comes with.
pub fn presets() -> &'static [Preset] {
    presets::all()
}

/// What is in a reading, in order: how many bands; how much it hisses, 0 to 1;
/// how loud the voice is and how loud what it speaks through, in dB; and for
/// each band how loud the voice is there and how much is let through, in dB.
pub const WIDTH: usize = 4 + 2 * MOST;

/// As loud as what is played is taken to be: −18 dB.
const PLAYED: f32 = 0.125;
/// The voice evened out is as loud as this.
const SPOKEN: f32 = 0.125;
/// The most samples worked on at once.
const RUN: usize = 64;
/// Notes told and not come to yet.
const WAITING: usize = 256;
/// Milliseconds the longest wait takes.
const LONGEST: f32 = 100.0;

pub struct Vocoder {
    panel: Panel,
    set: Settings,
    rate: f32,
    works: Option<Box<Works>>,
    /// The side-chain of the block to come, and whether there is one.
    key: Vec<f32>,
    keyed: usize,
    begun: bool,
    pace: Pace,
    mix: Glide,
    voice: Glide,
    output: Glide,
    watch: Arc<Watch>,
}

impl Default for Vocoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Vocoder {
    pub fn new() -> Self {
        let panel = Panel::new(params::infos());
        let set = Settings::read(&panel);
        Self {
            panel,
            set,
            rate: 48_000.0,
            works: None,
            key: Vec::new(),
            keyed: 0,
            begun: false,
            pace: Pace::default(),
            mix: Glide::at(set.mix),
            voice: Glide::at(set.voice),
            output: Glide::at(set.output),
            watch: Watch::new(WIDTH),
        }
    }

    fn aim(&mut self) {
        let over = self.pace.over();
        self.mix.go(self.set.mix, over);
        self.voice.go(self.set.voice, over);
        self.output.go(self.set.output, over);
    }

    fn wait(&self) -> usize {
        (self.panel.get(param::WAIT) * 1e-3 * self.rate).round() as usize
    }
}

impl Plugin for Vocoder {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Vocoder"
    }

    fn prepare(&mut self, rate: f32, block: usize) {
        self.rate = rate.max(8_000.0);
        self.key = vec![0.0; block.max(1)];
        self.keyed = 0;
        self.begun = false;
        self.pace.prepare(self.rate);
        let mut works = Box::new(Works::new(self.rate));
        works.wait = self.wait();
        works.settle(&self.set, 1.0);
        self.works = Some(works);
        self.aim();
    }

    fn set_sidechain(&mut self, detector: &[f32]) {
        let n = detector.len().min(self.key.len());
        for (to, x) in self.key.iter_mut().zip(detector) {
            *to = sound(*x);
        }
        self.keyed = n;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        let Some(works) = &mut self.works else {
            return;
        };
        self.begun = true;
        works.tell(notes);
        let keyed = std::mem::take(&mut self.keyed);
        self.key
            .get_mut(keyed..n)
            .into_iter()
            .flatten()
            .for_each(|x| *x = 0.0);
        // With nothing to speak, or to be spoken through, what is on this track
        // goes by as it is.
        works.there = keyed > 0 || self.set.layout == Layout::Alone;
        let watch = self.watch.on().then_some(&*self.watch);
        let mut at = 0;
        while at < n {
            if works.filled == 0 {
                works.moment(&self.set, watch);
            }
            let len = (n - at).min(works.piece - works.filled);
            let key = self.key.get(at..at + len).unwrap_or(&[]);
            let (l, r) = (&mut l[at..at + len], &mut r[at..at + len]);
            works.run(
                &self.set,
                l,
                r,
                key,
                [&mut self.mix, &mut self.voice, &mut self.output],
            );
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
        self.set = Settings::read(&self.panel);
        self.aim();
        if self.begun {
            return;
        }
        // Nothing has sounded yet: it begins as it is set.
        let wait = self.wait();
        if let Some(works) = &mut self.works {
            works.wait = wait;
            works.settle(&self.set, 1.0);
        }
    }

    fn all_notes_off(&mut self) {
        if let Some(works) = &mut self.works {
            works.held.clear();
            works.last.clear();
            works.waiting.clear();
        }
    }

    fn hears_notes(&self) -> bool {
        true
    }

    fn settled(&self) -> Option<u32> {
        Some(param::WAIT)
    }

    fn latency(&self) -> u32 {
        self.works.as_ref().map_or(0, |w| w.wait as u32)
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }
}

/// One that is not a number would be in everything that follows.
#[inline]
fn sound(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(-64.0, 64.0)
    } else {
        0.0
    }
}

/// Something on its way: how far in one piece, going there in `secs`.
#[inline]
fn part(piece: usize, rate: f32, secs: f32) -> f32 {
    1.0 - (-(piece as f32) / (secs * rate)).exp()
}

/// How the bands were last laid out.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Laid {
    bands: usize,
    crisp: bool,
    low: f32,
    high: f32,
    wide: f32,
}

struct Works {
    path: Path,
    rate: f32,
    /// Everything is decided anew every so many samples, a third of a
    /// millisecond, counted from when it was made; and is in a straight line in
    /// between. And how many of them have gone by.
    piece: usize,
    filled: usize,
    count: i64,
    there: bool,
    /// This track, kept back.
    wait: usize,
    line: [Vec<f32>; 2],
    at: usize,

    shape: Shape,
    laid: Laid,
    listens: Filters,
    speaks: [Filters; 2],
    /// How loud the voice is by band, and what it speaks through.
    voice: Row,
    synth: Row,
    /// What the tilt makes of each band, and that and the curve together.
    lean: Row,
    tilt: f32,
    curve: Row,
    formant: f32,
    /// Where in the voice each band is taken from.
    from: [From; MOST],
    /// How much of each band is let through on either side: now, and how that
    /// changes in a sample.
    gains: [Row; 2],
    steps: [Row; 2],

    /// The voice's loudness, for evening it out, and how much it hisses.
    level: f32,
    lift: f32,
    open: f32,
    hiss: f32,
    /// How much of the synth is noise: now and by the sample. And of the
    /// voice's own top.
    noise: [f32; 2],
    own: [f32; 2],
    /// 1 where it speaks, 0 where this track goes by; and how that changes.
    wet: [f32; 2],
    tops: [Biquad; 2],
    split: f32,
    seed: u32,

    buzz: Buzz,
    made: [Vec<f32>; 2],
    held: Held,
    last: Held,
    waiting: Vec<(i64, NoteEvent)>,
    slots: Slots,
    tones: [Tone; TONES],
    loud: [f32; TONES],
    /// The loudest there was in this piece, and for how many pieces there has
    /// been nothing.
    most: f32,
    quiet: u32,
    /// The loudest there was of what it speaks through since it was last told.
    played: f32,
    told: usize,
}

impl Works {
    fn new(rate: f32) -> Self {
        let piece = 16 * (rate / 50_000.0).ceil().max(1.0) as usize;
        let long = (LONGEST * 1e-3 * rate) as usize + 2;
        let none = [0.0; MOST];
        Self {
            path: Path::best(),
            rate,
            piece,
            filled: 0,
            count: 0,
            there: false,
            wait: 0,
            line: [vec![0.0; long], vec![0.0; long]],
            at: 0,
            shape: Shape::new(),
            laid: Laid::default(),
            listens: Filters::new(),
            speaks: [Filters::new(), Filters::new()],
            voice: none,
            synth: none,
            lean: [1.0; MOST],
            tilt: 0.0,
            curve: none,
            // Not one there can be: where the bands are from is worked out first.
            formant: 0.0,
            from: [From::default(); MOST],
            gains: [none; 2],
            steps: [none; 2],
            level: SPOKEN,
            lift: 1.0,
            open: 1.0,
            hiss: 0.0,
            noise: [0.0; 2],
            own: [0.0; 2],
            wet: [0.0; 2],
            tops: [Biquad::default(); 2],
            split: 0.0,
            seed: 0x6c07_8965,
            buzz: Buzz::new(64, piece),
            made: [vec![0.0; piece], vec![0.0; piece]],
            held: Held::default(),
            last: Held::default(),
            waiting: Vec::with_capacity(WAITING),
            slots: Slots::default(),
            tones: [Tone::default(); TONES],
            loud: [0.0; TONES],
            most: 0.0,
            quiet: 0,
            played: 0.0,
            told: 0,
        }
    }

    fn tell(&mut self, notes: &[NoteEvent]) {
        for ev in notes {
            if self.waiting.len() < WAITING {
                self.waiting.push((self.count + i64::from(ev.frame()), *ev));
            }
        }
    }

    /// Bring what is turned `part` of the way to where it is set.
    fn settle(&mut self, set: &Settings, part: f32) {
        let to = |now: f32, to: f32| {
            let next = now + (to - now) * part;
            if part >= 1.0 || (next - to).abs() < 1e-4 * to.abs().max(1e-3) {
                to
            } else {
                next
            }
        };
        let was = self.laid;
        let anew = was.bands != set.bands || was.crisp != set.crisp;
        let now = match anew {
            true => Laid {
                bands: set.bands,
                crisp: set.crisp,
                low: set.range[0],
                high: set.range[1],
                wide: set.wide,
            },
            false => Laid {
                low: to(was.low, set.range[0]),
                high: to(was.high, set.range[1]),
                wide: to(was.wide, set.wide),
                ..was
            },
        };
        if now != was {
            self.laid = now;
            self.shape.stages = if now.crisp { 4 } else { 2 };
            // Parts are never quite what is written on them.
            let off = |n: usize| match now.crisp {
                true => 0.0,
                false => 0.04 * ((n * 7 + 3) as f32 * 0.618_034).fract() - 0.02,
            };
            (self.shape).set(now.bands, [now.low, now.high], now.wide, self.rate, off);
        }
        if now != was || self.tilt != set.tilt {
            self.tilt = set.tilt;
            for (lean, hz) in self.lean.iter_mut().zip(&self.shape.middle) {
                let octaves = (hz / 1_000.0).log2().clamp(-4.0, 4.0);
                *lean = 10f32.powf(set.tilt * octaves / 20.0);
            }
        }
        if anew {
            // Other filters have nothing in them yet.
            self.listens.clear();
            self.speaks.iter_mut().for_each(Filters::clear);
            self.voice = [0.0; MOST];
            self.synth = [0.0; MOST];
            self.gains = [[0.0; MOST]; 2];
            // Those past the last band are stepped too, being in its eight, and
            // nothing would ever set theirs again.
            self.steps = [[0.0; MOST]; 2];
        }
        let formant = to(self.formant, set.formant);
        if now != was || formant != self.formant {
            self.formant = formant;
            for (from, middle) in self.from.iter_mut().zip(&self.shape.middle) {
                *from = From::at(self.shape.band(middle / formant), now.bands);
            }
        }
        for n in 0..now.bands {
            let want = set.gains[n] * self.lean[n];
            self.curve[n] = if anew { want } else { to(self.curve[n], want) };
        }
        if self.split != set.split {
            self.split = set.split;
            for (top, q) in self.tops.iter_mut().zip([0.541, 1.307]) {
                top.set(biquad_coeffs(
                    FilterMode::HighPass,
                    self.rate,
                    set.split,
                    q,
                    0.0,
                ));
            }
        }
    }

    /// Decide what the next piece is to be.
    fn moment(&mut self, set: &Settings, watch: Option<&Watch>) {
        let quick = |secs| part(self.piece, self.rate, secs);
        let (turned, slow, soon) = (quick(0.012), quick(0.3), quick(0.004));
        self.settle(set, turned);
        self.hold(set);
        self.rests();
        let n = self.shape.bands;
        let per = (self.piece as f32).recip();
        let wet = f32::from(u8::from(self.there));
        self.wet[1] = ((wet - self.wet[0]) * soon) * per;
        if (wet - self.wet[0]).abs() < 1e-4 || self.count == 0 {
            self.wet = [wet, 0.0];
        }
        self.told += self.piece;
        if self.told >= (self.rate * 0.01) as usize {
            self.told = 0;
            if let Some(watch) = watch {
                self.report(watch);
            }
        }
        if self.is_idle() {
            return;
        }
        if !set.freeze {
            self.weigh(set, slow, soon);
        }
        // What is let through of each band.
        let by = self.lift * self.open;
        let shared = PLAYED * (2.0 / n as f32).sqrt();
        let mut spoken = [0.0; MOST];
        for (spoken, from) in spoken[..n].iter_mut().zip(&self.from) {
            *spoken = from.level(&self.voice);
        }
        let toward = Toward {
            by,
            shared,
            white: set.white,
            spread: set.spread,
            per,
        };
        let (spoken, works) = (&spoken, &mut *self);
        on_path!(
            works.path,
            step_to(works: &mut Works, spoken: &Row, toward: Toward)
        );
        let hiss = if set.wave == 3 && set.layout == Layout::Alone {
            1.0
        } else {
            self.hiss * set.hiss
        };
        self.noise[1] = (hiss - self.noise[0]) * per;
        self.own[1] = (self.hiss * set.own * by - self.own[0]) * per;
        if set.layout == Layout::Alone {
            self.play(set);
        }
    }

    /// How loud the voice is, and whether it hisses.
    fn weigh(&mut self, set: &Settings, slow: f32, soon: f32) {
        let n = self.shape.bands;
        let (mut all, mut low, mut high) = (0.0f32, 0.0f32, 0.0f32);
        for k in 0..n {
            let p = self.voice[k] * self.voice[k];
            all += p;
            match self.shape.middle[k] {
                hz if hz < 1_800.0 => low += p,
                hz if hz > 3_200.0 => high += p,
                _ => {}
            }
        }
        let now = (0.5 * all).sqrt();
        // A gap between two words is not a quieter voice.
        let by = match now {
            now if now > self.level => slow * 15.0,
            now if now > 0.15 * self.level => slow,
            _ => slow * 0.1,
        };
        self.level += (now - self.level) * by.min(1.0);
        // Not what is hardly there: that would be the room.
        let lift = (SPOKEN / self.level.max(2e-3))
            .clamp(0.1, 16.0)
            .powf(set.even);
        self.lift += (lift - self.lift) * soon;
        let open = f32::from(u8::from(
            now >= set.gate * if self.open > 0.5 { 0.7 } else { 1.0 },
        ));
        self.open += (open - self.open) * soon;
        let share = high / (high + low + 1e-9);
        let x = ((share - 0.3) / 0.35).clamp(0.0, 1.0);
        self.hiss += (x * x * (3.0 - 2.0 * x) - self.hiss) * soon;
        if self.hiss < 1e-4 {
            self.hiss = 0.0;
        }
    }

    /// Whether there is nothing in it and nothing coming.
    fn is_idle(&self) -> bool {
        self.quiet as usize * self.piece > self.rate as usize / 2
    }

    /// Empty it, once there has been nothing for a while and nothing is left.
    fn rests(&mut self) {
        let left = self.voice.iter().fold(self.most, |m, x| m.max(*x));
        self.most = 0.0;
        let idle = self.is_idle();
        self.quiet = if left > 1e-5 {
            0
        } else {
            self.quiet.saturating_add(1)
        };
        if self.is_idle() && !idle {
            self.listens.clear();
            self.speaks.iter_mut().for_each(Filters::clear);
            self.voice = [0.0; MOST];
            self.gains = [[0.0; MOST]; 2];
        }
        if self.is_idle() {
            return;
        }
        let ([a, b], voice) = (&mut self.speaks, &mut self.listens);
        let (all, shape) = ([voice, a, b], &self.shape);
        on_path!(self.path, settle(all: [&mut Filters; 3], shape: &Shape));
        for x in self.voice.iter_mut().chain(&mut self.synth) {
            *x = if *x < 1e-9 { 0.0 } else { *x };
        }
    }

    /// Have the notes that began by now.
    fn hold(&mut self, set: &Settings) {
        let done = self
            .waiting
            .iter()
            .take_while(|w| w.0 <= self.count)
            .count();
        for k in 0..done {
            self.held.take(&self.waiting[k].1);
        }
        self.waiting.drain(..done);
        if self.is_idle() {
            return;
        }
        if !self.held.notes().is_empty() {
            self.last = self.held;
        }
        let held = match (self.held.notes().is_empty(), set.unplayed) {
            (false, _) => self.held,
            (true, Unplayed::Last) if !self.last.notes().is_empty() => self.last,
            (true, Unplayed::Nothing) => self.held,
            (true, _) => {
                let mut chord = Held::default();
                CHORDS[set.chord]
                    .1
                    .iter()
                    .for_each(|k| chord.on(set.note + k));
                chord
            }
        };
        let loud = &self.loud;
        self.slots.deal(held.notes(), |k| loud[k] == 0.0);
        let many = (held.notes().len().max(1) as f32).sqrt();
        let up = part(self.piece, self.rate, 0.004);
        let down = part(self.piece, self.rate, 0.06);
        for k in 0..TONES {
            let tone = &mut self.tones[k];
            let was = tone.f[1];
            let want = match self.slots.note(k) {
                Some(note) => {
                    let note = f32::from(note) + held.bend;
                    let hz = 440.0 * 2f32.powf((note - 69.0) / 12.0);
                    tone.f[1] = f64::from((hz / self.rate).min(0.4));
                    1.0 / many
                }
                None => 0.0,
            };
            tone.f[0] = if self.loud[k] == 0.0 { tone.f[1] } else { was };
            let by = if want > self.loud[k] { up } else { down };
            self.loud[k] += (want - self.loud[k]) * by;
            if want == 0.0 && self.loud[k] < 1e-4 {
                self.loud[k] = 0.0;
            }
            // What comes is as dense for any note; this is as loud.
            let even = 3.46 * PLAYED * (tone.f[1] as f32).sqrt();
            tone.gain = [self.loud[k] * even; 2];
        }
    }

    /// The next piece of the synth in here.
    fn play(&mut self, set: &Settings) {
        let square = set.wave == 1;
        let wide = 0.6 * set.spread;
        (self.buzz).run(
            self.count,
            &self.tones,
            set.unison,
            set.detune,
            wide,
            square,
        );
        for (made, tape) in self.made.iter_mut().zip(&self.buzz.tapes) {
            made.copy_from_slice(tape.piece(self.count, self.piece));
        }
    }

    fn report(&mut self, watch: &Watch) {
        let mut told = [0.0; WIDTH];
        let db = |x: f32| 20.0 * x.max(1e-6).log10();
        let n = self.shape.bands;
        told[0] = n as f32;
        told[1] = self.hiss;
        let all = |x: &Row| (0.5 * x[..n].iter().map(|x| x * x).sum::<f32>()).sqrt();
        told[2] = db(all(&self.voice));
        told[3] = db(0.5 * std::mem::take(&mut self.played));
        for k in 0..n {
            told[4 + k] = db(self.voice[k]);
            let through = self.gains[0][k].max(self.gains[1][k]) * self.synth[k];
            told[4 + MOST + k] = db(through);
        }
        watch.tell(&told);
    }

    /// Some of a piece.
    fn run(
        &mut self,
        set: &Settings,
        l: &mut [f32],
        r: &mut [f32],
        key: &[f32],
        knobs: [&mut Glide; 3],
    ) {
        let [mix, voice, output] = knobs;
        if self.is_idle() {
            return self.pass(set, l, r, key, [mix, voice, output]);
        }
        let (path, works) = (self.path, self);
        let knobs = [mix, voice, output];
        on_path!(
            path,
            sing(
                works: &mut Works,
                set: &Settings,
                l: &mut [f32],
                r: &mut [f32],
                key: &[f32],
                knobs: [&mut Glide; 3],
            )
        );
    }

    /// Some of a piece, with somebody speaking.
    #[inline(always)]
    fn sing<E: Eight>(
        &mut self,
        set: &Settings,
        l: &mut [f32],
        r: &mut [f32],
        key: &[f32],
        [mix, voice, output]: [&mut Glide; 3],
    ) {
        let secs = |s: f32| 1.0 - (-1.0 / (s * self.rate)).exp();
        let follow = [secs(set.attack), secs(set.release)];
        // What it speaks through is followed at a pace of its own.
        let others = [secs(0.004), secs(0.05)];
        let n = self.shape.eights();
        let noisy = if set.wave == 2 && set.layout == Layout::Alone {
            0.35
        } else {
            0.0
        };
        let make_up = if set.crisp { 1.02 } else { 0.9 };
        // Written before they are read, every time.
        let mut out = [E::all(0.0); RUN];
        let (mut loud, mut most) = (out, out);
        for (from, (l, r)) in (0..)
            .step_by(RUN)
            .zip(l.chunks_mut(RUN).zip(r.chunks_mut(RUN)))
        {
            let many = l.len();
            let none = [0.0f32; RUN];
            let (mut here, mut says, mut plays) = ([none; 2], none, [none; 2]);
            let (mut top, mut played) = (self.most, self.played);
            for i in 0..many {
                let x = [sound(l[i]), sound(r[i])];
                let x = match self.wait {
                    0 => x,
                    _ => self.keep(x),
                };
                (here[0][i], here[1][i]) = (x[0], x[1]);
                let key = key.get(from + i).copied().unwrap_or(0.0);
                let middle = 0.5 * (x[0] + x[1]);
                let (said, by) = match set.layout {
                    Layout::Spoken => (key, x),
                    Layout::Speaks => (middle, [key; 2]),
                    Layout::Alone => (middle, [0, 1].map(|s| self.made[s][self.filled + i])),
                };
                played = played.max(by[0].abs());
                top = top.max(said.abs()).max(match set.freeze {
                    true => by[0].abs().max(by[1].abs()),
                    false => 0.0,
                });
                let white = self.white() * PLAYED * 1.732;
                self.noise[0] += self.noise[1];
                let noise = self.noise[0].max(noisy);
                says[i] = said;
                for s in 0..2 {
                    plays[s][i] = by[s] + (white - by[s]) * noise;
                }
            }
            (self.most, self.played) = (top, played);
            let mut top = says;
            Biquad::chain(&mut self.tops, &mut top[..many], &mut [0.0; RUN][..many]);

            // Eight bands at a time, and all the samples of those.
            let mut sums = [[E::all(0.0); RUN]; 2];
            for k in 0..n {
                let says = &says[..many];
                (self.listens).some::<E>(&self.shape, k, says, &mut out, &mut loud);
                if !set.freeze {
                    if !set.crisp {
                        // A rectifier, and what is left after smoothing it.
                        for (loud, x) in loud[..many].iter_mut().zip(&out) {
                            *loud = x.abs() * E::all(1.57);
                        }
                    }
                    near::<E>(&mut self.voice, k, &loud[..many], follow);
                }
                for s in 0..2 {
                    let plays = &plays[s][..many];
                    (self.speaks[s]).some::<E>(&self.shape, k, plays, &mut out, &mut loud);
                    match s {
                        0 => most[..many].copy_from_slice(&loud[..many]),
                        _ => {
                            for (most, loud) in most[..many].iter_mut().zip(&loud) {
                                *most = most.most(*loud);
                            }
                        }
                    }
                    self.through::<E>(s, k, &out[..many], set.crisp, &mut sums[s]);
                }
                near::<E>(&mut self.synth, k, &most[..many], others);
            }

            for i in 0..many {
                let (mix, voiced, output) = (mix.next(), voice.next(), output.next());
                self.wet[0] += self.wet[1];
                self.own[0] += self.own[1];
                let by = self.wet[0];
                for (s, x) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                    let wet = sums[s][i].each().iter().sum::<f32>() * make_up;
                    let wet = wet + top[i] * self.own[0] * 1.4;
                    let here = here[s][i];
                    let spoken = wet * by + here * (1.0 - by);
                    *x = (here + (spoken - here) * mix + says[i] * voiced) * output;
                }
            }
            self.filled += many;
            self.count += many as i64;
        }
        if self.filled == self.piece {
            self.filled = 0;
        }
    }

    /// The same with nobody speaking: nothing is let through.
    fn pass(
        &mut self,
        set: &Settings,
        l: &mut [f32],
        r: &mut [f32],
        key: &[f32],
        [mix, voice, output]: [&mut Glide; 3],
    ) {
        for i in 0..l.len() {
            let here = [sound(l[i]), sound(r[i])];
            let here = match self.wait {
                0 => here,
                _ => self.keep(here),
            };
            let key = key.get(i).copied().unwrap_or(0.0);
            let middle = 0.5 * (here[0] + here[1]);
            let (says, plays) = match set.layout {
                Layout::Spoken => (key, here[0].abs().max(here[1].abs())),
                Layout::Speaks => (middle, key.abs()),
                Layout::Alone => (middle, 0.0),
            };
            self.wet[0] += self.wet[1];
            self.played = self.played.max(plays);
            self.most = self.most.max(says.abs());
            if set.freeze {
                self.most = self.most.max(plays);
            }
            let (mix, voiced, output) = (mix.next(), voice.next(), output.next());
            let dry = 1.0 - self.wet[0] * mix;
            l[i] = (here[0] * dry + says * voiced) * output;
            r[i] = (here[1] * dry + says * voiced) * output;
        }
        self.filled += l.len();
        self.count += l.len() as i64;
        if self.filled == self.piece {
            self.filled = 0;
        }
    }

    /// Eight bands of one side, each by as much as it is let through, onto what
    /// there is in `sums`.
    #[inline(always)]
    fn through<E: Eight>(&mut self, s: usize, k: usize, bands: &[E], crisp: bool, sums: &mut [E]) {
        // Neighbours are half a turn apart where they meet.
        let turns = E::of(&[1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0]);
        let (mut gain, step): (E, E) = (eight(&self.gains[s], k), eight(&self.steps[s], k));
        for (band, sum) in bands.iter().zip(sums) {
            gain = gain + step;
            let y = *band * gain;
            // An amplifier that gives when it is pushed.
            let y = match crisp {
                true => y,
                false => y / (E::all(1.0) + E::all(0.8) * y.abs()),
            };
            *sum = *sum + y * turns;
        }
        put(&mut self.gains[s], k, gain);
    }

    /// Put this in, and have what went in a while ago.
    fn keep(&mut self, x: [f32; 2]) -> [f32; 2] {
        let long = self.line[0].len();
        let from = (self.at + long - self.wait) % long;
        let mut out = [0.0; 2];
        for s in 0..2 {
            self.line[s][self.at] = x[s];
            out[s] = self.line[s][from];
        }
        self.at = (self.at + 1) % long;
        out
    }

    #[inline]
    fn white(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

#[inline(always)]
fn sing<E: Eight>(
    works: &mut Works,
    set: &Settings,
    l: &mut [f32],
    r: &mut [f32],
    key: &[f32],
    knobs: [&mut Glide; 3],
) {
    works.sing::<E>(set, l, r, key, knobs);
}

/// Bands `8·k` and the seven after it nearer to each of `to` in turn, up by the
/// first of `by` and down by the second.
#[inline(always)]
fn near<E: Eight>(row: &mut Row, k: usize, to: &[E], by: [f32; 2]) {
    let (up, down) = (E::all(by[0]), E::all(by[1]));
    let mut now: E = eight(row, k);
    for to in to {
        let off = *to - now;
        now = now + off * up.or(down, E::all(0.0), off);
    }
    put(row, k, now);
}

/// A place between the bands: which one is under it, how much further on it is,
/// and by how much what is there is turned down.
#[derive(Clone, Copy, Debug, Default)]
struct From {
    band: usize,
    next: usize,
    part: f32,
    by: f32,
}

impl From {
    /// Under the first it is as the first, and over the last there is soon nothing.
    fn at(at: f32, bands: usize) -> Self {
        let last = bands.max(1) - 1;
        let over = at - last as f32;
        let band = (at.max(0.0) as usize).min(last);
        Self {
            band,
            next: (band + 1).min(last),
            part: if over < 0.0 {
                (at - band as f32).max(0.0)
            } else {
                0.0
            },
            by: (1.0 - over.max(0.0) * 0.5).max(0.0),
        }
    }

    /// How loud it is there.
    #[inline]
    fn level(&self, bands: &Row) -> f32 {
        let (a, b) = (bands[self.band], bands[self.next]);
        (a + (b - a) * self.part) * self.by
    }
}

/// What the gains go towards, but for what differs by band.
#[derive(Clone, Copy)]
struct Toward {
    by: f32,
    shared: f32,
    white: f32,
    spread: f32,
    per: f32,
}

/// By how much the gain of each band is to change in a sample.
// `E` says which machine this copy is for.
#[allow(clippy::extra_unused_type_parameters)]
#[inline(always)]
fn step_to<E: Eight>(works: &mut Works, spoken: &Row, toward: Toward) {
    let Toward {
        by,
        shared,
        white,
        spread,
        per,
    } = toward;
    let mut gain: Row = [0.0; MOST];
    for k in 0..MOST {
        // As loud as it is if it is as loud as it should be; and brought there,
        // if it is not, by as much as is asked for.
        let even = exp2(white * log2(shared / works.synth[k].max(shared * 0.02)));
        gain[k] = spoken[k] * by * works.curve[k] * even / shared;
    }
    // Every second band leans to the right, and the others to the left.
    for (s, side) in [spread, -spread].into_iter().enumerate() {
        let lean = [side, -side].map(|x| (1.0 + x).min(1.0));
        for k in 0..MOST {
            let to = gain[k] * lean[k % 2];
            works.steps[s][k] = (to - works.gains[s][k]) * per;
        }
    }
}

#[inline(always)]
fn settle<E: Eight>(all: [&mut Filters; 3], shape: &Shape) {
    for filters in all {
        filters.settle::<E>(shape);
    }
}
