//! **The noise remover**: hiss, hum, a fan, whatever is there all the time in a recording,
//! turned down under what is not.
//!
//! It knows the noise before it begins: how loud each narrow band of it is, listened to
//! once where there was nothing else ([`learn`]) and kept with the song as this effect's
//! state ([`Noise`]). Then the sound is taken apart into the same bands some ninety times a
//! second, and each band is let through as far as there is more in it than the noise.
//!
//! How far is Wiener's rule on a guess at how much of a band is sound, and the guess is
//! Ephraim and Malah's: mostly what was let through a moment ago, and a little of what is
//! there now. A band that is only noise stays down by the same amount, where going by each
//! moment alone would let chance peaks through one by one, which is heard as chirping.
//!
//! Until it has listened it does nothing, and is as late as it always is.

use std::sync::Arc;

use applause_plugin::{Inbox, NoteEvent, ParamInfo, Plugin, PluginKind, TakesState, Watch};

use crate::fft::Real;

mod noise;
mod presets;
pub use noise::{learn, Noise};
pub use presets::presets;

/// How many pieces the picture of a sound is in, and where the first begins and the last
/// ends, in Hz.
pub const COLUMNS: usize = 56;
pub const RANGE: (f32, f32) = (40.0, 18_000.0);
/// What is in a reading: how loud each piece is going in, and then coming out, in dB for
/// each Hz of it.
pub const WIDTH: usize = 2 * COLUMNS;
/// The quietest told.
pub const FLOOR: f32 = -170.0;
/// How many pieces of nothing it goes on with once all is out, so that the picture sees it
/// come to rest.
const STILL: usize = 24;

/// The most it turns down by, in dB.
pub const MOST: f32 = 40.0;
/// Every moment of the sound is in this many pieces of it.
const OVER: usize = 4;
/// How long a piece is at least, in seconds: as long as tells one note's overtones from
/// the next's.
const LONG: f32 = 0.036;

/// How many samples are taken apart at once at this rate.
pub fn size(rate: f32) -> usize {
    ((LONG * rate) as usize).next_power_of_two().clamp(256, 1 << 14)
}

pub fn make() -> Box<dyn Plugin> {
    Box::new(NoiseRemover::new())
}

/// Where a learned noise is left for the one that plays.
pub struct Desk {
    inbox: Inbox<Option<Noise>>,
}

impl TakesState for Desk {
    fn put_state(&self, state: Option<&[u8]>) {
        self.inbox.put(Box::new(state.and_then(Noise::from_bytes)));
    }
}

pub struct NoiseRemover {
    sr: f32,
    most_db: f32,
    over_db: f32,
    smooth: f32,
    listen: bool,

    desk: Arc<Desk>,
    noise: Box<Option<Noise>>,
    /// How much power each bin of the noise has, at this size and rate, times how far over
    /// it a sound has to be.
    under: Vec<f32>,

    n: usize,
    step: usize,
    fft: Real,
    window: Vec<f32>,
    /// What came in last, the newest at the end, and what is still to come out, the next
    /// at the beginning.
    past: [Vec<f32>; 2],
    ahead: [Vec<f32>; 2],
    /// How far into the next step it is.
    at: usize,
    re: [Vec<f32>; 2],
    im: [Vec<f32>; 2],
    sound: Vec<f32>,
    power: Vec<f32>,
    /// How much of each bin was let through last, and how far over the noise that was.
    gain: Vec<f32>,
    clean: Vec<f32>,
    /// Which pieces of the picture each bin is in.
    columns: Vec<u8>,
    share: Vec<f32>,
    /// Samples since anything came in.
    quiet: usize,

    watch: Arc<Watch>,
    told: Vec<f32>,
    turn: usize,
}

impl NoiseRemover {
    pub const AMOUNT: u32 = 0;
    pub const OVER: u32 = 1;
    pub const SMOOTH: u32 = 2;
    pub const LISTEN: u32 = 3;

    pub fn new() -> Self {
        let mut out = Self {
            sr: 48_000.0,
            most_db: 14.0,
            over_db: 3.0,
            smooth: 50.0,
            listen: false,
            desk: Arc::new(Desk { inbox: Inbox::new() }),
            noise: Box::new(None),
            under: Vec::new(),
            n: 0,
            step: 1,
            fft: Real::new(4),
            window: Vec::new(),
            past: Default::default(),
            ahead: Default::default(),
            at: 0,
            re: Default::default(),
            im: Default::default(),
            sound: Vec::new(),
            power: Vec::new(),
            gain: Vec::new(),
            clean: Vec::new(),
            columns: Vec::new(),
            share: vec![0.0; COLUMNS],
            quiet: usize::MAX,
            watch: Watch::new(WIDTH),
            told: vec![FLOOR; WIDTH],
            turn: 0,
        };
        out.lay_out();
        out
    }

    /// Everything for this rate.
    fn lay_out(&mut self) {
        let n = size(self.sr);
        if n != self.n {
            self.n = n;
            self.step = n / OVER;
            self.fft = Real::new(n);
            // The root of a bell, once on the way in and once on the way out.
            let along = |k: usize| std::f32::consts::PI * (k as f32 + 0.5) / n as f32;
            self.window = (0..n).map(|k| along(k).sin()).collect();
            let (long, bins) = (|| [0, 1].map(|_| vec![0.0; n]), n / 2 + 1);
            (self.past, self.ahead) = (long(), long());
            self.sound = vec![0.0; n];
            self.re = [0, 1].map(|_| vec![0.0; bins]);
            self.im = self.re.clone();
            (self.power, self.gain, self.clean) = (vec![0.0; bins], vec![1.0; bins], vec![0.0; bins]);
            self.under = vec![0.0; bins];
        }
        let hz = self.sr / n as f32;
        self.share.fill(0.0);
        self.columns = (0..=n / 2)
            .map(|k| {
                let column = column(k as f32 * hz);
                if let Some(c) = column {
                    self.share[c] += hz;
                }
                column.map_or(u8::MAX, |c| c as u8)
            })
            .collect();
        self.level();
    }

    /// The noise as it is counted here. Does not allocate: it is done when a noise
    /// arrives, while the song plays.
    fn level(&mut self) {
        let Some(noise) = self.noise.as_ref() else {
            return;
        };
        let hz = self.sr / self.n as f32;
        // A bell takes half the power, and a bin has the power of its width.
        let each = 0.5 * self.n as f32 * self.n as f32 * hz * 0.5;
        let over = 10f32.powf(self.over_db / 10.0);
        for (k, u) in self.under.iter_mut().enumerate() {
            *u = noise.at(k as f32 * hz) * each * over + 1e-20;
        }
    }

    /// One more piece: from what came in last to what is still to come out.
    fn piece(&mut self) {
        let n = self.n;
        for side in 0..2 {
            let x = self.past[side].iter().zip(&self.window);
            self.sound.iter_mut().zip(x).for_each(|(s, (x, w))| *s = x * w);
            self.fft.forward(&self.sound, &mut self.re[side], &mut self.im[side]);
        }
        let ([lr, rr], [li, ri]) = (&self.re, &self.im);
        for (k, p) in self.power.iter_mut().enumerate() {
            // The louder side says: what is on one side alone is not half noise.
            let [l, r] = [lr[k] * lr[k] + li[k] * li[k], rr[k] * rr[k] + ri[k] * ri[k]];
            *p = l.max(r);
        }
        self.weigh();
        let watched = self.watch.on();
        if watched {
            self.tell();
        }
        let back = 1.0 / (n as f32 * OVER as f32 / 2.0);
        for side in 0..2 {
            for ((re, im), g) in self.re[side].iter_mut().zip(&mut self.im[side]).zip(&self.gain) {
                let g = if self.listen { 1.0 - g } else { *g };
                (*re, *im) = (*re * g, *im * g);
            }
            self.fft.back(&self.re[side], &self.im[side], &mut self.sound);
            let ahead = &mut self.ahead[side];
            ahead.copy_within(self.step.., 0);
            ahead[n - self.step..].fill(0.0);
            for ((a, s), w) in ahead.iter_mut().zip(&self.sound).zip(&self.window) {
                *a += s * w * back;
            }
        }
    }

    /// How much of each bin is let through now.
    fn weigh(&mut self) {
        if self.noise.is_none() {
            self.gain.fill(1.0);
            return;
        }
        let least = 10f32.powf(-self.most_db / 20.0);
        // From a guess that is half of what there is now to one that hardly moves.
        let held = 0.90 + 0.095 * self.smooth / 100.0;
        let bins = self.power.len();
        let mut was = self.power[0];
        for k in 0..bins {
            // With its neighbours, which are as likely to be one sound with it.
            let here = self.power[k];
            let next = self.power[(k + 1).min(bins - 1)];
            let level = 0.25 * was + 0.5 * here + 0.25 * next;
            was = here;
            let over = level / self.under[k];
            let now = (over - 1.0).max(0.0);
            // What is far over the noise is sound, and is not waited for.
            let held = if over > 16.0 { held.min(0.5) } else { held };
            let guess = held * self.clean[k] + (1.0 - held) * now;
            let gain = guess / (1.0 + guess);
            self.clean[k] = gain * gain * over.min(1e6);
            self.gain[k] = gain.max(least);
        }
    }

    fn tell(&mut self) {
        // Every other piece is as often as it can be drawn.
        self.turn = (self.turn + 1) % 2;
        if self.turn != 0 {
            return;
        }
        let mut sums = [[0.0f32; COLUMNS]; 2];
        for ((c, p), g) in self.columns.iter().zip(&self.power).zip(&self.gain) {
            if let Some(c) = (*c != u8::MAX).then_some(usize::from(*c)) {
                sums[0][c] += p;
                sums[1][c] += p * g * g;
            }
        }
        let each = 0.5 * (self.n as f32 * self.n as f32) * 0.5;
        for (k, told) in self.told.iter_mut().enumerate() {
            let c = k % COLUMNS;
            // A piece that is narrower than a bin has none of its own, and is told as the
            // one before it.
            let density = sums[k / COLUMNS][c] / (each * self.share[c].max(1e-3));
            *told = if self.share[c] > 0.0 { (10.0 * (density + 1e-20).log10()).max(FLOOR) } else { f32::NAN };
        }
        for side in self.told.chunks_mut(COLUMNS) {
            let mut last = side.iter().copied().find(|x| x.is_finite()).unwrap_or(FLOOR);
            for x in side {
                if x.is_finite() {
                    last = *x;
                } else {
                    *x = last;
                }
            }
        }
        self.watch.tell(&self.told);
    }

    fn rest(&mut self) {
        for side in self.past.iter_mut().chain(&mut self.ahead) {
            side.fill(0.0);
        }
        self.gain.fill(1.0);
        self.clean.fill(0.0);
        (self.at, self.quiet) = (0, usize::MAX);
    }
}

/// Which piece of the picture a frequency is in.
pub fn column(hz: f32) -> Option<usize> {
    let along = (hz / RANGE.0).ln() / (RANGE.1 / RANGE.0).ln();
    (0.0..1.0).contains(&along).then_some((along * COLUMNS as f32) as usize)
}

/// The middle of a piece, in Hz.
pub fn middle(column: usize) -> f32 {
    RANGE.0 * (RANGE.1 / RANGE.0).powf((column as f32 + 0.5) / COLUMNS as f32)
}

impl Default for NoiseRemover {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for NoiseRemover {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Noise Remover"
    }

    fn prepare(&mut self, sr: f32, _block: usize) {
        self.sr = sr.max(8_000.0);
        self.desk.inbox.take(&mut self.noise);
        self.lay_out();
        self.rest();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        if self.desk.inbox.take(&mut self.noise) {
            self.level();
        }
        let n = l.len().min(r.len());
        let mut from = 0;
        while from < n {
            let len = (n - from).min(self.step - self.at);
            let (l, r) = (&mut l[from..from + len], &mut r[from..from + len]);
            let silent = l.iter().chain(r.iter()).all(|x| *x == 0.0);
            self.quiet = if silent { self.quiet.saturating_add(len) } else { 0 };
            // What is asleep has nothing in it, and stays where it is in its step.
            if self.quiet < 2 * self.n + STILL * self.step {
                let to = self.n - self.step + self.at;
                for (side, x) in [l, r].into_iter().enumerate() {
                    let past = &mut self.past[side][to..to + len];
                    let ahead = &self.ahead[side][self.at..self.at + len];
                    for ((x, past), ahead) in x.iter_mut().zip(past).zip(ahead) {
                        *past = if x.abs() < 1e9 { *x } else { 0.0 };
                        *x = *ahead;
                    }
                }
            }
            self.at += len;
            if self.at == self.step {
                self.at = 0;
                if self.quiet < 2 * self.n + STILL * self.step {
                    self.piece();
                    for side in &mut self.past {
                        side.copy_within(self.step.., 0);
                    }
                } else if self.quiet != usize::MAX {
                    self.rest();
                }
            }
            from += len;
        }
    }

    fn latency(&self) -> u32 {
        self.n as u32
    }

    fn params(&self) -> Vec<ParamInfo> {
        let rest = Self::new();
        let new = |id, name: &str, min, max, value, default| ParamInfo::new(id, name, min, max, value).with_default(default);
        vec![
            new(Self::AMOUNT, "turns down dB", 0.0, MOST, self.most_db, rest.most_db),
            new(Self::OVER, "noise is up to dB", -6.0, 15.0, self.over_db, rest.over_db),
            new(Self::SMOOTH, "smooth %", 0.0, 100.0, self.smooth, rest.smooth),
            ParamInfo::choice(Self::LISTEN, "hear", &["What is left", "What is taken"], f32::from(self.listen)).with_default(0.0),
        ]
    }

    fn set_param(&mut self, id: u32, value: f32) {
        if !value.is_finite() {
            return;
        }
        match id {
            Self::AMOUNT => self.most_db = value.clamp(0.0, MOST),
            Self::OVER => {
                self.over_db = value.clamp(-6.0, 15.0);
                self.level();
            }
            Self::SMOOTH => self.smooth = value.clamp(0.0, 100.0),
            Self::LISTEN => self.listen = value >= 0.5,
            _ => {}
        }
    }

    fn takes_state(&self) -> Option<Arc<dyn TakesState>> {
        Some(self.desk.clone())
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }
}
