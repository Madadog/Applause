//! **The chorus and the flanger**: the sound beside itself, a few thousandths
//! of a second late and never the same few. Longer and from more places it is
//! many playing as one; shorter, and round again, it is a comb drawn through
//! the sound.
//!
//! As they come, both are the loops they always were. Anything more runs the
//! one loop of `Weave`: up to four voices a side, each a head on a tape that
//! moves no faster than a tape can, read through four samples and not two, so
//! that it keeps its top.

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, SongPosition, Watch};

use super::common::*;
use super::lfo::{round_beats, round_names, Round, Shape};

/// The most voices there are on a side.
pub const VOICES: usize = 4;
/// Numbers in a reading: how late each voice is, in milliseconds, the left
/// side's and then the right side's.
pub const WIDTH: usize = 2 * VOICES;
/// Readings a second, while the sound is on.
pub const READINGS: f32 = 90.0;

/// How far round each voice is from the first.
const APART: [f64; VOICES] = [0.0, 0.5, 0.25, 0.75];
/// And how much longer it is than the first when all stand still.
const LONGER: [f32; VOICES] = [1.0, 1.21, 0.83, 1.43];
/// How often it is worked out again where every voice goes.
const EVERY: usize = 16;
/// The most a voice may catch up or fall behind, in samples a sample.
const FASTEST: f32 = 0.5;
/// How much of everything the voices play may be fed back to them, where there
/// is more than one.
const MOST_BACK: f32 = 0.95;
/// And how quickly it gets that fast.
const PULL: f32 = 0.005;

/// What both of them can do that neither could, and what moves them.
struct Weave {
    sr: f32,
    buf: [Vec<f32>; 2],
    write: usize,
    rate: f32,
    /// Milliseconds: the shortest, and how much longer it gets.
    time: Glide,
    depth: Glide,
    feedback: Glide,
    mix: Glide,
    shape: Shape,
    sync: bool,
    division: f32,
    round: Round,
    /// How far behind the left side the right one is, in turns.
    apart: Glide,
    voices: usize,
    levels: [Glide; VOICES],
    width: Glide,
    cuts: [Cut; 2],
    cut_hz: [f32; 2],
    /// Where every voice is, in samples, each side's.
    heads: [[f32; VOICES]; 2],
    /// And how fast it is moving, in samples a sample.
    by: [[f32; VOICES]; 2],
    /// How much of the finer reading there is: it comes in, like the rest.
    fine: Glide,
    pace: Pace,
    running: bool,
    /// Whether every voice has caught up with where it should be.
    there: bool,
    watch: Arc<Watch>,
    since: u32,
    said: [f32; WIDTH],
}

/// What a processor of this kind starts as, which is what it always was.
struct Usual {
    rate: f32,
    time: f32,
    depth: f32,
    feedback: f32,
    mix: f32,
    apart: f32,
}

impl Weave {
    fn new(usual: &Usual) -> Self {
        let mut levels = [Glide::at(0.0); VOICES];
        levels[0] = Glide::at(1.0);
        Self {
            sr: 48_000.0,
            buf: [vec![0.0; 1], vec![0.0; 1]],
            write: 0,
            rate: usual.rate,
            time: Glide::at(usual.time),
            depth: Glide::at(usual.depth),
            feedback: Glide::at(usual.feedback),
            mix: Glide::at(usual.mix),
            shape: Shape::Sine,
            sync: false,
            division: 8.0,
            round: Round::new(),
            apart: Glide::at(usual.apart),
            voices: 1,
            levels,
            width: Glide::at(1.0),
            cuts: [Cut::new(true, 20.0), Cut::new(false, 20_000.0)],
            cut_hz: [20.0, 20_000.0],
            heads: [[0.0; VOICES]; 2],
            by: [[0.0; VOICES]; 2],
            fine: Glide::at(0.0),
            pace: Pace::default(),
            running: false,
            there: true,
            watch: Watch::new(WIDTH),
            since: 0,
            said: [0.0; WIDTH],
        }
    }

    fn prepare(&mut self, sr: f32, room: f32) {
        self.sr = sr.max(1.0);
        let max = (self.sr * room) as usize + 4;
        self.buf = [vec![0.0; max], vec![0.0; max]];
        self.write = 0;
        self.pace.prepare(self.sr);
        self.round = Round::new();
        self.running = false;
        for cut in &mut self.cuts {
            cut.prepare(self.sr);
        }
        let one = [
            &mut self.time,
            &mut self.depth,
            &mut self.feedback,
            &mut self.mix,
            &mut self.apart,
            &mut self.width,
        ];
        one.into_iter().for_each(Glide::arrive);
        self.levels.iter_mut().for_each(Glide::arrive);
        self.by = Default::default();
    }

    fn cut(&mut self, which: usize, hz: f32) {
        self.cut_hz[which] = hz;
        self.cuts[which].go(hz, self.pace.over());
    }

    fn voices(&mut self, n: usize) {
        self.voices = n.clamp(1, VOICES);
        let level = 1.0 / (self.voices as f32).sqrt();
        for (v, at) in self.levels.iter_mut().enumerate() {
            at.go(if v < self.voices { level } else { 0.0 }, self.pace.over());
        }
    }

    /// Whether there is nothing in use that `usual` had not.
    fn is_plain(&self, usual: &Usual) -> bool {
        self.shape == Shape::Sine
            && !self.sync
            && self.voices == 1
            && self.time.to() == usual.time
            && self.apart.to() == usual.apart
            && self.width.to() == 1.0
            && self.cuts.iter().all(Cut::is_open)
            && [&self.time, &self.depth, &self.feedback, &self.mix]
                .iter()
                .all(|g| g.still())
            && [&self.apart, &self.width]
                .iter()
                .chain(&self.levels.each_ref())
                .all(|g| g.still())
    }

    /// Whether the old loop can have it: not before the finer reading has gone
    /// out again.
    fn settle(&mut self, usual: &Usual) -> bool {
        let plain = self.is_plain(usual);
        self.fine
            .go(if plain { 0.0 } else { 1.0 }, self.pace.over());
        let there = !self.running || self.there;
        plain && self.fine.now() == 0.0 && self.fine.still() && there
    }

    /// The furthest behind a voice can be, in samples.
    fn longest(&self) -> f32 {
        (self.buf[0].len() as f32 - 5.0).max(2.0)
    }

    /// Where a voice goes, in samples, after so many turns.
    fn goes(&self, turns: f64, side: usize, voice: usize) -> f32 {
        let behind = f64::from(self.apart.now()) * side as f64 + APART[voice];
        let up = self.shape.after(turns + behind) * 0.5 + 0.5;
        let ms = self.time.now() * LONGER[voice] + self.depth.now() * up;
        (ms * 0.001 * self.sr).clamp(2.0, self.longest())
    }

    /// The new loop, taking the two old oscillators on and leaving them where
    /// the old loop would have.
    fn run(&mut self, lfos: [&mut Lfo; 2], l: &mut [f32], r: &mut [f32]) {
        let beats = self.sync.then(|| round_beats(self.division));
        if !self.running {
            // From where the old loop left them, whatever shape is wanted now.
            let from = f64::from(lfos[0].phase);
            self.round.set(from);
            let wanted = std::mem::replace(&mut self.shape, Shape::Sine);
            for s in 0..2 {
                self.heads[s] = [0, 1, 2, 3].map(|v| self.goes(from, s, v));
            }
            self.shape = wanted;
        }
        self.running = true;
        let longest = self.longest();
        for (k, (l, r)) in l.chunks_mut(EVERY).zip(r.chunks_mut(EVERY)).enumerate() {
            let n = l.len();
            let turns = self.round.next(k * EVERY, n, beats, self.rate, self.sr);
            for g in [&mut self.time, &mut self.depth, &mut self.apart] {
                g.skip(n as u32);
            }
            let mut by = [[0.0f32; VOICES]; 2];
            self.there = true;
            for (s, by) in by.iter_mut().enumerate() {
                for (v, by) in by.iter_mut().enumerate() {
                    let to = self.goes(turns, s, v);
                    let silent = self.levels[v].still() && self.levels[v].now() == 0.0;
                    if silent {
                        // It may jump where nobody hears it.
                        self.heads[s][v] = to;
                    }
                    let far = to - self.heads[s][v];
                    let last = self.by[s][v];
                    // All the way at once only at a speed it may have: a block
                    // can end a sample after the last time this was worked out.
                    let near = far.abs() <= 0.3 * EVERY as f32;
                    *by = match near && far.abs() <= FASTEST * n as f32 {
                        true => far / n as f32,
                        false => {
                            // Pulling away and slowing down again, neither of
                            // them at once.
                            self.there = false;
                            let speed = (2.0 * PULL * far.abs()).sqrt().min(FASTEST);
                            let most = PULL * n as f32;
                            let by = last + (speed.copysign(far) - last).clamp(-most, most);
                            // Overtaking where it is going it may not run out
                            // of what is kept.
                            let head = self.heads[s][v];
                            let n = n as f32;
                            by.clamp((2.0 - head) / n, (longest - head) / n)
                        }
                    };
                    self.by[s][v] = *by;
                }
            }
            let used = (0..VOICES)
                .rev()
                .find(|v| self.levels[*v].now() > 0.0 || !self.levels[*v].still())
                .map_or(0, |v| v + 1);
            let len = self.buf[0].len();
            for i in 0..n {
                let dry = [l[i], r[i]];
                let fine = self.fine.next();
                let mut wet = [0.0f32; 2];
                let mut whole = 0.0;
                for v in 0..used {
                    let level = self.levels[v].next();
                    whole += level;
                    for s in 0..2 {
                        let head = &mut self.heads[s][v];
                        *head += by[s][v];
                        let mut x = read_cubic(&self.buf[s], self.write, *head);
                        if fine < 1.0 {
                            let rough = read_frac(&self.buf[s], self.write, *head);
                            x = rough + (x - rough) * fine;
                        }
                        wet[s] += x * level;
                    }
                }
                // Several voices are together louder than one: no more of them
                // goes round again than dies away.
                let feedback = match whole > 1.0 {
                    true => self
                        .feedback
                        .next()
                        .clamp(-MOST_BACK / whole, MOST_BACK / whole),
                    false => self.feedback.next(),
                };
                for s in 0..2 {
                    self.buf[s][self.write] = fd(dry[s] + wet[s] * feedback);
                }
                self.write = (self.write + 1) % len;
                for cut in &mut self.cuts {
                    wet = cut.step(wet);
                }
                let wet = spread(wet, self.width.next());
                let mix = self.mix.next();
                l[i] = (1.0 - mix) * dry[0] + mix * wet[0];
                r[i] = (1.0 - mix) * dry[1] + mix * wet[1];
            }
        }
        let turns = self.round.turns();
        lfos[0].phase = turns.rem_euclid(1.0) as f32;
        lfos[1].phase = (turns + f64::from(self.apart.now())).rem_euclid(1.0) as f32;
    }

    /// Say where the voices are. In silence, where they were: nothing that
    /// cannot be heard is worth drawing.
    fn report(&mut self, lfo: f32, l: &[f32], r: &[f32]) {
        self.since += l.len() as u32;
        if (self.since as f32) < self.sr / READINGS {
            return;
        }
        self.since = 0;
        let both = l.iter().chain(r).step_by(4);
        let loud = both.fold(0.0f32, |m, x| m.max(x.abs())) > 1e-5;
        if loud || self.said[0] == 0.0 {
            for s in 0..2 {
                for v in 0..VOICES {
                    let at = match self.running {
                        true => self.heads[s][v],
                        false => self.goes(f64::from(lfo), s, v),
                    };
                    self.said[s * VOICES + v] = at / self.sr * 1_000.0;
                }
            }
        }
        self.watch.tell(&self.said);
    }
}

pub struct Chorus {
    weave: Weave,
    lfos: [Lfo; 2],
}

impl Chorus {
    pub const RATE: u32 = 0;
    pub const DEPTH: u32 = 1;
    pub const MIX: u32 = 2;
    pub const VOICES: u32 = 3;
    pub const TIME: u32 = 4;
    pub const SHAPE: u32 = 5;
    pub const SYNC: u32 = 6;
    pub const DIVISION: u32 = 7;
    pub const APART: u32 = 8;
    pub const FEEDBACK: u32 = 9;
    pub const LOW_CUT: u32 = 10;
    pub const HIGH_CUT: u32 = 11;
    pub const WIDTH: u32 = 12;

    const USUAL: Usual = Usual {
        rate: 0.8,
        time: 12.0,
        depth: 4.0,
        feedback: 0.0,
        mix: 0.4,
        // quarter-cycle offset for stereo width
        apart: 0.25,
    };

    pub fn new() -> Self {
        Self {
            weave: Weave::new(&Self::USUAL),
            lfos: [Lfo::new(0.0), Lfo::new(Self::USUAL.apart)],
        }
    }

    fn run_plain(&mut self, l: &mut [f32], r: &mut [f32]) {
        let w = &mut self.weave;
        let base = Self::USUAL.time * 0.001 * w.sr;
        let depth = w.depth.now() * 0.001 * w.sr;
        let (dry, wet) = (1.0 - w.mix.now(), w.mix.now());
        let [buf_l, buf_r] = &mut w.buf;
        let [mut lfo_l, mut lfo_r] = self.lfos;
        let (rate, sr, len, mut write) = (w.rate, w.sr, buf_l.len(), w.write);
        for i in 0..l.len().min(r.len()) {
            buf_l[write] = l[i];
            buf_r[write] = r[i];
            let dl = base + depth * (lfo_l.next(rate, sr) * 0.5 + 0.5);
            let dr = base + depth * (lfo_r.next(rate, sr) * 0.5 + 0.5);
            let wl = read_frac(buf_l, write, dl);
            let wr = read_frac(buf_r, write, dr);
            l[i] = dry * l[i] + wet * wl;
            r[i] = dry * r[i] + wet * wr;
            write = (write + 1) % len;
        }
        self.lfos = [lfo_l, lfo_r];
        self.weave.write = write;
    }
}

impl Default for Chorus {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Chorus {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Chorus"
    }
    fn prepare(&mut self, sr: f32, _block: usize) {
        // Up to about 60 ms.
        self.weave.prepare(sr, 0.06);
        self.lfos = [Lfo::new(0.0), Lfo::new(Self::USUAL.apart)];
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        if self.weave.settle(&Self::USUAL) && self.weave.feedback.now() == 0.0 {
            self.weave.running = false;
            self.run_plain(l, r);
        } else {
            let [a, b] = &mut self.lfos;
            self.weave.run([a, b], l, r);
        }
        self.weave.round.done();
        self.weave.pace.begun();
        if self.weave.watch.on() {
            self.weave.report(self.lfos[0].phase, l, r);
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        let w = &self.weave;
        let on = |v: bool| v as u8 as f32;
        vec![
            ParamInfo::new(Self::RATE, "rate Hz", 0.05, 5.0, w.rate).log(),
            ParamInfo::new(Self::DEPTH, "depth ms", 0.0, 10.0, w.depth.to()),
            ParamInfo::new(Self::MIX, "mix", 0.0, 1.0, w.mix.to()).with_default(0.4),
            ParamInfo::stepped(Self::VOICES, "voices", 1.0, 4.0, w.voices as f32),
            ParamInfo::new(Self::TIME, "delay ms", 2.0, 25.0, w.time.to()).log(),
            ParamInfo::choice(Self::SHAPE, "shape", &Shape::NAMES, w.shape as u8 as f32),
            ParamInfo::choice(Self::SYNC, "sync", &["Off", "On"], on(w.sync)),
            ParamInfo::choice(Self::DIVISION, "division", &round_names(), w.division),
            ParamInfo::new(Self::APART, "sides apart", 0.0, 180.0, w.apart.to() * 360.0),
            ParamInfo::new(Self::FEEDBACK, "feedback", -0.8, 0.8, w.feedback.to()),
            ParamInfo::new(Self::LOW_CUT, "low cut", 20.0, 1_000.0, w.cut_hz[0]).log(),
            ParamInfo::new(Self::HIGH_CUT, "high cut", 500.0, 20_000.0, w.cut_hz[1]).log(),
            ParamInfo::new(Self::WIDTH, "width", 0.0, 2.0, w.width.to()),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        let plain = !self.weave.running && self.weave.is_plain(&Self::USUAL);
        self.weave.pace.at_once = id <= Self::MIX && plain;
        self.turn(id, value);
        self.weave.pace.at_once = false;
    }
    fn turn(&mut self, id: u32, value: f32) {
        let w = &mut self.weave;
        let over = w.pace.over();
        match id {
            Self::RATE => w.rate = value.clamp(0.01, 10.0),
            Self::DEPTH => w.depth.go(value.clamp(0.0, 20.0), over * 4),
            Self::MIX => w.mix.go(value.clamp(0.0, 1.0), over),
            Self::VOICES => w.voices(value.round().max(1.0) as usize),
            Self::TIME => w.time.go(value.clamp(2.0, 25.0), over * 4),
            Self::SHAPE => w.shape = Shape::at(value),
            Self::SYNC => w.sync = value >= 0.5,
            Self::DIVISION => w.division = value.max(0.0),
            Self::APART => w.apart.go(value.clamp(0.0, 180.0) / 360.0, over * 4),
            Self::FEEDBACK => w.feedback.go(value.clamp(-0.8, 0.8), over),
            Self::LOW_CUT => w.cut(0, value.clamp(20.0, 1_000.0)),
            Self::HIGH_CUT => w.cut(1, value.clamp(500.0, 20_000.0)),
            Self::WIDTH => w.width.go(value.clamp(0.0, 2.0), over),
            _ => {}
        }
    }
    fn follows_song(&self) -> bool {
        true
    }
    fn set_song(&mut self, song: &[SongPosition]) {
        self.weave.round.song(song);
    }
    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.weave.watch))
    }
}

pub struct Flanger {
    weave: Weave,
    lfos: [Lfo; 2],
}

impl Flanger {
    pub const RATE: u32 = 0;
    pub const DEPTH: u32 = 1;
    pub const FEEDBACK: u32 = 2;
    pub const MIX: u32 = 3;
    pub const TIME: u32 = 4;
    pub const SHAPE: u32 = 5;
    pub const SYNC: u32 = 6;
    pub const DIVISION: u32 = 7;
    pub const APART: u32 = 8;
    pub const LOW_CUT: u32 = 9;
    pub const HIGH_CUT: u32 = 10;
    pub const WIDTH: u32 = 11;

    const USUAL: Usual = Usual {
        rate: 0.3,
        time: 1.0,
        depth: 3.0,
        feedback: 0.5,
        mix: 0.5,
        // anti-phase for a wide sweep
        apart: 0.5,
    };

    pub fn new() -> Self {
        Self {
            weave: Weave::new(&Self::USUAL),
            lfos: [Lfo::new(0.0), Lfo::new(Self::USUAL.apart)],
        }
    }

    /// How loud each of `at` comes out, in dB, while the voice is `ms` late.
    pub fn response<'a>(
        ms: f32,
        feedback: f32,
        mix: f32,
        at: impl Iterator<Item = f32> + 'a,
    ) -> impl Iterator<Item = f32> + 'a {
        at.map(move |hz| {
            let turn = std::f32::consts::TAU * hz * ms * 0.001;
            let (c, s) = (turn.cos(), -turn.sin());
            // z / (1 − fz), with the dry sound beside it.
            let (a, b) = (1.0 - feedback * c, -feedback * s);
            let by = (a * a + b * b).max(1e-9);
            let (re, im) = ((c * a + s * b) / by, (s * a - c * b) / by);
            let (re, im) = (1.0 - mix + mix * re, mix * im);
            10.0 * (re * re + im * im).max(1e-9).log10()
        })
    }

    fn run_plain(&mut self, l: &mut [f32], r: &mut [f32]) {
        let w = &mut self.weave;
        let base = Self::USUAL.time * 0.001 * w.sr;
        let depth = w.depth.now() * 0.001 * w.sr;
        let feedback = w.feedback.now();
        let (dry, wet) = (1.0 - w.mix.now(), w.mix.now());
        let [buf_l, buf_r] = &mut w.buf;
        let [mut lfo_l, mut lfo_r] = self.lfos;
        let (rate, sr, len, mut write) = (w.rate, w.sr, buf_l.len(), w.write);
        for i in 0..l.len().min(r.len()) {
            let dl = base + depth * (lfo_l.next(rate, sr) * 0.5 + 0.5);
            let dr = base + depth * (lfo_r.next(rate, sr) * 0.5 + 0.5);
            let wl = read_frac(buf_l, write, dl);
            let wr = read_frac(buf_r, write, dr);
            buf_l[write] = fd(l[i] + wl * feedback);
            buf_r[write] = fd(r[i] + wr * feedback);
            l[i] = dry * l[i] + wet * wl;
            r[i] = dry * r[i] + wet * wr;
            write = (write + 1) % len;
        }
        self.lfos = [lfo_l, lfo_r];
        self.weave.write = write;
    }
}

impl Default for Flanger {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Flanger {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Flanger"
    }
    fn prepare(&mut self, sr: f32, _block: usize) {
        // Up to about 30 ms.
        self.weave.prepare(sr, 0.03);
        self.lfos = [Lfo::new(0.0), Lfo::new(Self::USUAL.apart)];
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        if self.weave.settle(&Self::USUAL) {
            self.weave.running = false;
            self.run_plain(l, r);
        } else {
            let [a, b] = &mut self.lfos;
            self.weave.run([a, b], l, r);
        }
        self.weave.round.done();
        self.weave.pace.begun();
        if self.weave.watch.on() {
            self.weave.report(self.lfos[0].phase, l, r);
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        let w = &self.weave;
        let on = |v: bool| v as u8 as f32;
        vec![
            ParamInfo::new(Self::RATE, "rate Hz", 0.05, 5.0, w.rate).log(),
            ParamInfo::new(Self::DEPTH, "depth ms", 0.0, 10.0, w.depth.to()),
            ParamInfo::new(Self::FEEDBACK, "feedback", -0.95, 0.95, w.feedback.to()),
            ParamInfo::new(Self::MIX, "mix", 0.0, 1.0, w.mix.to()).with_default(0.5),
            ParamInfo::new(Self::TIME, "delay ms", 0.1, 10.0, w.time.to()).log(),
            ParamInfo::choice(Self::SHAPE, "shape", &Shape::NAMES, w.shape as u8 as f32),
            ParamInfo::choice(Self::SYNC, "sync", &["Off", "On"], on(w.sync)),
            ParamInfo::choice(Self::DIVISION, "division", &round_names(), w.division),
            ParamInfo::new(Self::APART, "sides apart", 0.0, 180.0, w.apart.to() * 360.0),
            ParamInfo::new(Self::LOW_CUT, "low cut", 20.0, 1_000.0, w.cut_hz[0]).log(),
            ParamInfo::new(Self::HIGH_CUT, "high cut", 500.0, 20_000.0, w.cut_hz[1]).log(),
            ParamInfo::new(Self::WIDTH, "width", 0.0, 2.0, w.width.to()),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        let plain = !self.weave.running && self.weave.is_plain(&Self::USUAL);
        self.weave.pace.at_once = id <= Self::MIX && plain;
        self.turn(id, value);
        self.weave.pace.at_once = false;
    }
    fn turn(&mut self, id: u32, value: f32) {
        let w = &mut self.weave;
        let over = w.pace.over();
        match id {
            Self::RATE => w.rate = value.clamp(0.01, 10.0),
            Self::DEPTH => w.depth.go(value.clamp(0.0, 15.0), over * 4),
            Self::FEEDBACK => w.feedback.go(value.clamp(-0.95, 0.95), over),
            Self::MIX => w.mix.go(value.clamp(0.0, 1.0), over),
            Self::TIME => w.time.go(value.clamp(0.1, 10.0), over * 4),
            Self::SHAPE => w.shape = Shape::at(value),
            Self::SYNC => w.sync = value >= 0.5,
            Self::DIVISION => w.division = value.max(0.0),
            Self::APART => w.apart.go(value.clamp(0.0, 180.0) / 360.0, over * 4),
            Self::LOW_CUT => w.cut(0, value.clamp(20.0, 1_000.0)),
            Self::HIGH_CUT => w.cut(1, value.clamp(500.0, 20_000.0)),
            Self::WIDTH => w.width.go(value.clamp(0.0, 2.0), over),
            _ => {}
        }
    }
    fn follows_song(&self) -> bool {
        true
    }
    fn set_song(&mut self, song: &[SongPosition]) {
        self.weave.round.song(song);
    }
    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.weave.watch))
    }
}
