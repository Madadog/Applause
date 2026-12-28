//! **The transient shaper**: how hard a sound begins, and how long it stays.
//!
//! It goes by how a level *moves* and not by where it is ([`law`]), so there is
//! no threshold to find and a part played softly is shaped like one played
//! hard. All of the sound at once, or what is low and what is high each by
//! itself: a kick with less boom under hats with more bite.
//!
//! It is on time to the sample. It cannot know of a hit before the hit is there,
//! so the gain gets to it over the first half a millisecond.
//!
//! What comes out too loud can be clipped, and there are two ways to. As it is,
//! nothing gets over the top, and what the clip folds back is heard as false
//! tones. Clean ([`Through`]), there are none, but it is four samples late, says
//! so ([`Plugin::latency`]), and a loud sound gets a little over the top: a flat
//! one is made of overtones that do not fit.

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, Watch};

use self::law::{Envelopes, Four, Law, Set, LANES};
use super::common::{Glide, Pace};
use super::level::{self, clipped, exp2, lin, Highest, DB};
use super::multiband::split::{place, Filter, OVER, UNDER};
use crate::parts::curve::{Shaved, Through, Wait, LATE};

pub mod law;
mod presets;
pub use presets::presets;

/// Readings a second told to whoever is watching.
pub const READINGS: f32 = 500.0;
/// What is in one, in order: the loudest sample in and out, and how far all of
/// it or what is low is turned, and what is high. All in dB.
pub const WIDTH: usize = 4;
/// The quietest level told, in dB.
pub const FLOOR: f32 = -90.0;

/// The most that is turned up or down, in dB.
pub const MOST: f32 = 24.0;
/// Where the filters of what it listens to are out of the way, in Hz.
pub const LISTENS: (f32, f32) = (20.0, 20_000.0);

/// Half a turn of the lowest note that is one level, in seconds.
const HALF: f32 = 0.012_5;
/// Samples between one place of the crossover on its way and the next, and
/// between one look at whether there is anything left and the next.
const STEP: usize = law::MANY;
const CHUNK: usize = 64;

pub fn make() -> Box<dyn Plugin> {
    Box::new(Transient::new())
}

pub struct Transient {
    sr: f32,
    /// Attack and sustain, of all or of what is low, and of what is high.
    much_db: [[f32; 2]; 2],
    apart: bool,
    split_hz: f32,
    set: Set,
    listens: [f32; 2],
    link_pc: f32,
    output_db: f32,
    mix_pc: f32,
    clips: bool,
    clip_db: f32,
    clean: bool,

    /// How much is dry and how much wet, the link, how far apart low and high
    /// are, whether it clips and at what: where each is now.
    at: [Glide; 6],
    much: [[Glide; 2]; 2],
    split_at: Glide,
    pace: Pace,
    law: Law,
    /// Where that is going, and in how many [`STEP`]s.
    law_to: Law,
    law_left: u32,

    /// Into low and high, twice over.
    split: [Filter<LANES>; 2],
    /// What it listens to of the whole.
    ears: [Filter<LANES>; 2],
    high: Highest<LANES>,
    envelopes: Envelopes,
    /// What the clip takes away, and the sound waiting for it.
    shaved: [Through; 2],
    waits: [Wait; 2],
    /// Whether it is late, and clips clean: what it was set to before its first
    /// block.
    late: bool,
    begun: bool,
    done: usize,
    quiet: bool,
    asleep: bool,
    report: Report,
}

/// Where each of [`Transient::at`] is, after how much is dry and how much wet.
const LINK: usize = 2;
const APART: usize = 3;
const CLIPS: usize = 4;
const TOP: usize = 5;

impl Transient {
    pub const ATTACK: u32 = 0;
    pub const SUSTAIN: u32 = 1;
    pub const HIGH_ATTACK: u32 = 2;
    pub const HIGH_SUSTAIN: u32 = 3;
    pub const WORKS_ON: u32 = 10;
    pub const SPLIT: u32 = 11;
    pub const ATTACK_MS: u32 = 20;
    pub const SUSTAIN_MS: u32 = 21;
    pub const SENSITIVITY: u32 = 22;
    pub const QUIET: u32 = 23;
    pub const LISTENS_FROM: u32 = 30;
    pub const LISTENS_TO: u32 = 31;
    pub const LINK: u32 = 40;
    pub const OUTPUT: u32 = 50;
    pub const MIX: u32 = 51;
    pub const CLIP: u32 = 52;
    pub const CLIP_AT: u32 = 53;
    pub const CLEAN: u32 = 54;

    pub fn new() -> Self {
        let mut out = Self {
            sr: 48_000.0,
            much_db: [[0.0; 2]; 2],
            apart: false,
            split_hz: 500.0,
            set: Set {
                attack_ms: 15.0,
                sustain_ms: 250.0,
                sensitivity: 0.5,
                quiet_db: -70.0,
            },
            listens: [LISTENS.0, LISTENS.1],
            link_pc: 100.0,
            output_db: 0.0,
            mix_pc: 100.0,
            clips: false,
            clip_db: -1.0,
            clean: false,
            at: [Glide::at(0.0); 6],
            much: [[Glide::at(0.0); 2]; 2],
            split_at: Glide::at(0.0),
            pace: Pace::default(),
            law: Law::default(),
            law_to: Law::default(),
            law_left: 0,
            split: [Filter::default(); 2],
            ears: [Filter::default(); 2],
            high: Highest::new(),
            envelopes: Envelopes::silent(&Law::default()),
            shaved: Default::default(),
            waits: Default::default(),
            late: false,
            begun: false,
            done: 0,
            quiet: true,
            asleep: true,
            report: Report::new(),
        };
        out.aim();
        out
    }

    /// Send everything to where it was put.
    fn aim(&mut self) {
        let over = if self.asleep { 0 } else { self.pace.over() };
        let mix = self.mix_pc / 100.0;
        let to = [
            1.0 - mix,
            mix * lin(self.output_db),
            self.link_pc / 100.0,
            self.apart as u8 as f32,
            self.clips as u8 as f32,
            lin(self.clip_db),
        ];
        for (at, to) in self.at.iter_mut().zip(to) {
            at.go(to, over);
        }
        // What is high goes with the rest of it unless it is by itself.
        let much = match self.apart {
            true => self.much_db,
            false => [self.much_db[0]; 2],
        };
        for (at, to) in self.much.iter_mut().flatten().zip(much.iter().flatten()) {
            at.go(to / DB, over);
        }
        self.split_at.go(self.split_hz.ln(), over);

        (self.law_to, self.law_left) = (Law::new(&self.set, self.sr), over / STEP as u32);
        if over == 0 {
            self.law_there();
        }
        let half = HALF * self.sr;
        let short = match self.apart {
            true => (0.7 / self.split_hz).clamp(0.002, HALF) * self.sr,
            false => half,
        };
        self.high.each = [half, half, short, short].map(|x| (x / 3.0).ceil());
        let [from, to] = self.listens.map(|hz| place(hz, self.sr));
        for lane in 0..LANES {
            self.ears[0].set(lane, from, OVER);
            self.ears[1].set(lane, to, UNDER);
        }
        if over == 0 {
            self.tune();
        }
    }

    /// The crossover for where it is now.
    fn tune(&mut self) {
        let at = place(self.split_at.now().exp(), self.sr);
        for f in &mut self.split {
            for lane in 0..LANES {
                f.set(lane, at, if lane < 2 { UNDER } else { OVER });
            }
        }
    }

    /// The next few samples: no more than are left of a [`STEP`].
    fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        let silent = level::peak(l) == 0.0 && level::peak(r) == 0.0;
        if self.asleep && silent {
            self.done = (self.done + l.len()) % CHUNK;
            return;
        }
        self.asleep = false;
        self.quiet &= silent;
        let n = l.len().min(STEP);
        let mut parts = [[0.0; LANES]; STEP];
        let mut much = [[[0.0; LANES]; 2]; STEP];
        let mut at = [[0.0; 6]; STEP];
        for i in 0..n {
            // What is not a number would never leave.
            let [x, y] = [l[i], r[i]].map(|x| if x.abs() < 1e9 { x } else { 0.0 });
            parts[i] = [x, y, x, y];
            at[i] = self.at.each_mut().map(Glide::next);
            let [low, high] = self.much.each_mut().map(|m| m.each_mut().map(Glide::next));
            much[i] = [0, 1].map(|k| [low[k], low[k], high[k], high[k]]);
        }
        let mut level = parts;
        let level = &mut level[..n];
        self.part(&mut parts[..n], &at);
        if self.apart {
            level.copy_from_slice(&parts[..n]);
        } else if self.listens != [LISTENS.0, LISTENS.1] {
            for f in &mut self.ears {
                level.iter_mut().for_each(|x| *x = f.step(x));
            }
        }
        for (x, at) in level.iter_mut().zip(&at) {
            let high = self.high.step(x);
            let other = [high[1], high[0], high[3], high[2]];
            for lane in 0..LANES {
                let (one, other) = (high[lane], other[lane]);
                let top = if other > one { other } else { one };
                x[lane] = one + (top - one) * at[LINK];
            }
        }
        self.envelopes.run(&self.law, level, &much[..n]);
        self.report.turned(level);
        for gain in level.as_flattened_mut() {
            *gain = exp2(*gain);
        }
        for i in 0..n {
            let [dry, wet, ..] = at[i];
            let mut out = [0.0; LANES];
            for lane in 0..LANES {
                out[lane] = parts[i][lane] * (dry + wet * level[i][lane]);
            }
            (l[i], r[i]) = (out[0] + out[2], out[1] + out[3]);
        }
        self.clip(&mut l[..n], &mut r[..n], &at);
        self.ran(n);
    }

    /// What is low and what is high of both sides, as far as they are apart; or
    /// all of it, and nothing.
    #[inline(always)]
    fn part(&mut self, x: &mut [Four], at: &[[f32; 6]; STEP]) {
        let going = at[..x.len()].iter().any(|at| at[APART] > 0.0);
        for (x, at) in x.iter_mut().zip(at) {
            let whole = [x[0], x[1], 0.0, 0.0];
            if going {
                let two = self.split[0].step(x);
                let two = self.split[1].step(&two);
                for lane in 0..LANES {
                    x[lane] = whole[lane] + (two[lane] - whole[lane]) * at[APART];
                }
            } else {
                *x = whole;
            }
        }
    }

    /// A soft clip, if there is to be one: clean and late, or as it is and on
    /// time, with what that folds back.
    fn clip(&mut self, l: &mut [f32], r: &mut [f32], at: &[[f32; 6]; STEP]) {
        let n = l.len();
        if self.late {
            for (s, x) in [l, r].into_iter().enumerate() {
                let mut off = [0.0; STEP];
                for i in 0..n {
                    off[i] = x[i] / at[i][TOP];
                }
                self.shaved[s].run(Shaved, &mut off[..n]);
                self.waits[s].run(x);
                for i in 0..n {
                    x[i] += off[i] * at[i][TOP] * at[i][CLIPS];
                }
            }
            return;
        }
        if at[..n].iter().all(|at| at[CLIPS] == 0.0) {
            return;
        }
        for side in [l, r] {
            for (x, at) in side.iter_mut().zip(at) {
                *x += clipped(*x, at[TOP]) * at[CLIPS];
            }
        }
    }

    fn ran(&mut self, n: usize) {
        self.done += n;
        if self.done.is_multiple_of(STEP) {
            let still = self.split_at.still();
            self.split_at.skip(STEP as u32);
            if !still {
                self.tune();
            }
            if self.law_left > 0 {
                self.law.nearer(&self.law_to, 1.0 / self.law_left as f32);
                self.law_left -= 1;
            }
        }
        if self.done < CHUNK {
            return;
        }
        self.done = 0;
        if self.at[APART].still() && !self.apart {
            self.split.iter_mut().for_each(Filter::clear);
        }
        let filters = self.split.iter_mut().chain(&mut self.ears);
        let left = filters.fold(0.0f32, |m, f| m.max(f.tidy()));
        let quiet = std::mem::replace(&mut self.quiet, true);
        if quiet && left < 1e-9 && self.envelopes.rest(&self.law) {
            self.sleep();
        }
    }

    /// Nothing is going on, and whatever was on its way has arrived.
    fn sleep(&mut self) {
        let filters = self.split.iter_mut().chain(&mut self.ears);
        filters.for_each(Filter::clear);
        self.high.fill([0.0; LANES]);
        self.shaved.iter_mut().for_each(Through::clear);
        self.waits.iter_mut().for_each(Wait::clear);

        self.asleep = true;
        for g in self.at.iter_mut().chain(self.much.iter_mut().flatten()) {
            g.arrive();
        }
        self.split_at.arrive();
        self.tune();
        self.law_there();
    }

    /// Be at the law it is going to.
    fn law_there(&mut self) {
        (self.law, self.law_left) = (self.law_to, 0);
        if self.asleep {
            self.envelopes = Envelopes::silent(&self.law);
        }
    }
}

impl Default for Transient {
    fn default() -> Self {
        Self::new()
    }
}

/// What is told to a watcher.
struct Report {
    watch: Arc<Watch>,
    on: bool,
    step: usize,
    left: usize,
    peaks: [f32; 2],
    /// How far each has been turned, whichever way was further.
    turned: Four,
}

impl Report {
    fn new() -> Self {
        Self {
            watch: Watch::new(WIDTH),
            on: false,
            step: 96,
            left: 96,
            peaks: [0.0; 2],
            turned: [0.0; LANES],
        }
    }

    fn begin(&mut self) {
        self.left = self.step;
        self.peaks = [0.0; 2];
        self.turned = [0.0; LANES];
    }

    #[inline(always)]
    fn turned(&mut self, gain: &[Four]) {
        if self.on {
            for (k, x) in gain.as_flattened().iter().enumerate() {
                let most = &mut self.turned[k % LANES];
                *most = if x.abs() > most.abs() { *x } else { *most };
            }
        }
    }

    fn peak(&mut self, side: usize, l: &[f32], r: &[f32]) {
        if self.on {
            self.peaks[side] = self.peaks[side].max(level::peak(l)).max(level::peak(r));
        }
    }

    fn done(&mut self, n: usize) {
        if !self.on {
            return;
        }
        self.left -= n;
        if self.left == 0 {
            let [fed, out] = self.peaks.map(|x| level::db(x).max(FLOOR));
            let [a, b, c, d] = self.turned;
            let further = |a: f32, b: f32| DB * if a.abs() > b.abs() { a } else { b };
            self.watch.tell(&[fed, out, further(a, b), further(c, d)]);
            self.begin();
        }
    }
}

impl Plugin for Transient {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Transient Shaper"
    }

    fn prepare(&mut self, sr: f32, _block: usize) {
        self.sr = sr.max(8_000.0);
        self.pace.prepare(self.sr);
        (self.quiet, self.done) = (true, 0);
        (self.late, self.begun) = (self.clean, false);
        self.sleep();
        self.report.step = ((self.sr / READINGS) as usize).max(1);
        self.report.begin();
        self.aim();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        self.report.on = self.report.watch.on();
        self.begun = true;
        let n = l.len().min(r.len());
        let mut from = 0;
        while from < n {
            // It wakes at the first sample there is, wherever the block began.
            let len = match level::silent(&l[from..n], &r[from..n]) {
                quiet @ 1.. if self.asleep => quiet,
                _ => (n - from).min(STEP - self.done % STEP),
            };
            let len = match self.report.on {
                true => len.min(self.report.left),
                false => len,
            };
            let (l, r) = (&mut l[from..from + len], &mut r[from..from + len]);
            self.report.peak(0, l, r);
            self.run(l, r);
            self.report.peak(1, l, r);
            self.report.done(len);
            from += len;
        }
        self.pace.begun();
    }

    /// What it is late by was told when it was made; after that it stays.
    fn settled(&self) -> Option<u32> {
        Some(Self::CLEAN)
    }

    fn latency(&self) -> u32 {
        match self.late {
            true => LATE as u32,
            false => 0,
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        let new = |id, name: &str, min, max, value, default| {
            ParamInfo::new(id, name, min, max, value).with_default(default)
        };
        let much = |id, name: &str, value| new(id, name, -MOST, MOST, value, 0.0);
        let rest = Self::new();
        let [[attack, sustain], [high_attack, high_sustain]] = self.much_db;
        let (from, to) = LISTENS;
        let groups = [
            (
                "Shape",
                vec![
                    much(Self::ATTACK, "attack dB", attack),
                    much(Self::SUSTAIN, "sustain dB", sustain),
                    much(Self::HIGH_ATTACK, "high attack dB", high_attack),
                    much(Self::HIGH_SUSTAIN, "high sustain dB", high_sustain),
                    ParamInfo::choice(
                        Self::WORKS_ON,
                        "works on",
                        &["All of it", "Low and high"],
                        self.apart as u8 as f32,
                    )
                    .with_default(0.0),
                    new(
                        Self::SPLIT,
                        "split Hz",
                        60.0,
                        10_000.0,
                        self.split_hz,
                        rest.split_hz,
                    )
                    .log(),
                ],
            ),
            (
                "Listens",
                vec![
                    new(
                        Self::ATTACK_MS,
                        "attack length ms",
                        1.0,
                        100.0,
                        self.set.attack_ms,
                        rest.set.attack_ms,
                    )
                    .log(),
                    new(
                        Self::SUSTAIN_MS,
                        "sustain length ms",
                        20.0,
                        2_000.0,
                        self.set.sustain_ms,
                        rest.set.sustain_ms,
                    )
                    .log(),
                    new(
                        Self::SENSITIVITY,
                        "sensitivity %",
                        0.0,
                        100.0,
                        100.0 * self.set.sensitivity,
                        100.0 * rest.set.sensitivity,
                    ),
                    new(
                        Self::QUIET,
                        "lets be under dB",
                        -90.0,
                        -20.0,
                        self.set.quiet_db,
                        rest.set.quiet_db,
                    ),
                    new(
                        Self::LISTENS_FROM,
                        "listens from Hz",
                        from,
                        2_000.0,
                        self.listens[0],
                        from,
                    )
                    .log(),
                    new(
                        Self::LISTENS_TO,
                        "listens to Hz",
                        200.0,
                        to,
                        self.listens[1],
                        to,
                    )
                    .log(),
                    new(Self::LINK, "stereo link %", 0.0, 100.0, self.link_pc, 100.0),
                ],
            ),
            (
                "Out",
                vec![
                    new(Self::OUTPUT, "output dB", -24.0, 24.0, self.output_db, 0.0),
                    new(Self::MIX, "mix %", 0.0, 100.0, self.mix_pc, 100.0),
                    ParamInfo::choice(Self::CLIP, "clips", &["Off", "On"], self.clips as u8 as f32)
                        .with_default(0.0),
                    new(
                        Self::CLIP_AT,
                        "clips at dB",
                        -24.0,
                        0.0,
                        self.clip_db,
                        rest.clip_db,
                    ),
                    ParamInfo::choice(
                        Self::CLEAN,
                        "oversampling",
                        &["Off", "4x"],
                        self.clean as u8 as f32,
                    )
                    .with_default(0.0),
                ],
            ),
        ];
        let each = |(section, list): (&str, Vec<ParamInfo>)| -> Vec<ParamInfo> {
            list.into_iter().map(|p| p.in_section(section)).collect()
        };
        groups.into_iter().flat_map(each).collect()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        if !value.is_finite() {
            return;
        }
        let much = value.clamp(-MOST, MOST);
        match id {
            Self::ATTACK => self.much_db[0][0] = much,
            Self::SUSTAIN => self.much_db[0][1] = much,
            Self::HIGH_ATTACK => self.much_db[1][0] = much,
            Self::HIGH_SUSTAIN => self.much_db[1][1] = much,
            Self::WORKS_ON => self.apart = value >= 0.5,
            Self::SPLIT => self.split_hz = value.clamp(60.0, 10_000.0),
            Self::ATTACK_MS => self.set.attack_ms = value.clamp(1.0, 100.0),
            Self::SUSTAIN_MS => self.set.sustain_ms = value.clamp(20.0, 2_000.0),
            Self::SENSITIVITY => self.set.sensitivity = value.clamp(0.0, 100.0) / 100.0,
            Self::QUIET => self.set.quiet_db = value.clamp(-90.0, -20.0),
            Self::LISTENS_FROM => self.listens[0] = value.clamp(LISTENS.0, 2_000.0),
            Self::LISTENS_TO => self.listens[1] = value.clamp(200.0, LISTENS.1),
            Self::LINK => self.link_pc = value.clamp(0.0, 100.0),
            Self::OUTPUT => self.output_db = value.clamp(-24.0, 24.0),
            Self::MIX => self.mix_pc = value.clamp(0.0, 100.0),
            Self::CLIP => self.clips = value >= 0.5,
            Self::CLIP_AT => self.clip_db = value.clamp(-24.0, 0.0),
            Self::CLEAN => {
                self.clean = value >= 0.5;
                if !self.begun {
                    self.late = self.clean;
                }
            }
            _ => return,
        }
        self.aim();
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.report.watch))
    }
}
