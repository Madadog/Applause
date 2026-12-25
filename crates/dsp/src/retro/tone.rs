//! **Tone oscillators**: anything that goes round, as a list of the moments it
//! changes.
//!
//! There are two kinds of wave here. A [pulse](Wave::Pulse) has two edges, as
//! wide apart as you like. [Steps](Steps) are up to 4096 levels of equal
//! length, each flat or (when a drawn wave is smoothed) sloping to the next;
//! every other wave is some number of them, the smooth triangle being two that
//! slope.
//!
//! Phases are 32-bit integers with the whole cycle in them, so that going round
//! is exact, and cutting a block in two changes nothing.
//!
//! # More steps than can be heard
//!
//! A wave of 4096 steps at middle C changes a million times a second. Nothing
//! above twenty thousand of that is heard, and the edges that make it are
//! most of the cost, so a [`Table`] also keeps itself with its steps averaged
//! in pairs, and in fours, and so on, and [`Table::at`] gives the coarsest that
//! still changes at least [`ENOUGH`] times a sample.
//!
//! # Two at once
//!
//! When one oscillator restarts the other (hard sync), turns it upside down
//! (ring modulation) or lets it through (the AY's envelope), what is heard
//! changes at the edges of both, and which came first matters. [`pair`] walks
//! the two together, an edge at a time.

use super::edge::{Kernel, Line, TAPS};

/// Changes a sample below which a table is not made coarser.
const ENOUGH: f32 = 4.0;
/// A whole cycle, in a phase's units.
const CYCLE: i64 = 1 << 32;

/// The steps of one cycle of a wave, as they are used.
#[derive(Clone, Copy)]
pub struct Steps<'a> {
    /// The level each begins at.
    pub from: &'a [f32],
    /// How far each climbs before the next begins. Empty when they are flat.
    pub climb: &'a [f32],
}

/// What one oscillator plays.
#[derive(Clone, Copy)]
pub enum Wave<'a> {
    Off,
    /// High until `width` of the way round, and low for the rest. `grow` is
    /// how much the width changes each sample, in the same units.
    Pulse {
        width: u32,
        grow: i32,
    },
    Steps(Steps<'a>),
    /// Steps heard only while a pulse is high, and the bottom otherwise: what
    /// the SID does with two waves at once when one of them is the pulse.
    Gated(Steps<'a>, u32),
}

/// A wave's steps, at every coarseness.
#[derive(Clone, Default)]
pub struct Table {
    from: Vec<f32>,
    climb: Vec<f32>,
    /// Where each coarseness begins in those, and how many steps it has.
    sizes: Vec<(usize, usize)>,
    smooth: bool,
}

impl Table {
    /// Room for a wave of `steps`, so that [`fill`](Self::fill) need not ask
    /// for any.
    pub fn with_room(steps: usize) -> Table {
        Table {
            from: Vec::with_capacity(steps * 2),
            climb: Vec::with_capacity(steps * 2),
            sizes: Vec::with_capacity(16),
            smooth: false,
        }
    }

    pub fn of(levels: &[f32], smooth: bool) -> Table {
        let mut t = Table::with_room(levels.len());
        t.fill(levels.len(), smooth, |k| levels[k]);
        t
    }

    /// Become the wave whose `steps` levels are `level(0)`, `level(1)`….
    /// `smooth` draws a straight line from each to the next.
    pub fn fill(&mut self, steps: usize, smooth: bool, level: impl Fn(usize) -> f32) {
        self.from.clear();
        self.climb.clear();
        self.sizes.clear();
        self.smooth = smooth;
        self.from.extend((0..steps).map(level));
        let (mut at, mut n) = (0, steps);
        loop {
            self.sizes.push((at, n));
            if smooth {
                for k in 0..n {
                    let next = self.from[at + (k + 1) % n];
                    self.climb.push(next - self.from[at + k]);
                }
            }
            // Coarser is only ever wanted of a wave with many steps.
            if n % 2 == 1 || n <= 16 {
                break;
            }
            for k in 0..n / 2 {
                let (a, b) = (self.from[at + 2 * k], self.from[at + 2 * k + 1]);
                // A line keeps its points; a step keeps its area.
                self.from.push(if smooth { a } else { (a + b) * 0.5 });
            }
            at += n;
            n /= 2;
        }
    }

    /// Become one whole smooth cycle made of slopes: `(level, climb)`.
    pub fn slopes(&mut self, pieces: &[(f32, f32)]) {
        self.from.clear();
        self.climb.clear();
        self.sizes.clear();
        self.smooth = true;
        self.from.extend(pieces.iter().map(|p| p.0));
        self.climb.extend(pieces.iter().map(|p| p.1));
        self.sizes.push((0, pieces.len()));
    }

    /// The steps to play at `inc` a sample.
    #[inline]
    pub fn at(&self, inc: u32) -> Steps<'_> {
        let cycles = inc as f32 / CYCLE as f32;
        let mut pick = self.sizes.first().copied().unwrap_or((0, 0));
        for &(at, n) in self.sizes.iter().skip(1) {
            if (n as f32) * cycles < ENOUGH {
                break;
            }
            pick = (at, n);
        }
        let (at, n) = pick;
        Steps {
            from: &self.from[at..at + n],
            climb: match self.smooth {
                true => &self.climb[at..at + n],
                false => &[],
            },
        }
    }

    /// How many steps it was made with.
    pub fn steps(&self) -> usize {
        self.sizes.first().map_or(0, |s| s.1)
    }

    /// The levels it was made with.
    pub fn levels(&self) -> &[f32] {
        &self.from[..self.steps()]
    }
}

/// How loud, and whether the chip can only go one way from silence.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Gain {
    pub base: f32,
    /// How much it changes each sample, from `base` on.
    pub grow: f32,
    /// How many samples ago it was at `base`. Counted, and not added up, so
    /// that a block cut in two comes to the same to the last bit.
    pub since: u32,
    /// Added to the wave first: 1 for a chip whose levels start at nothing.
    pub lift: f32,
}

impl Gain {
    pub fn silent(&self) -> bool {
        self.base == 0.0 && self.grow == 0.0
    }

    /// `t` samples on.
    #[inline]
    pub fn at(&self, t: f32) -> f32 {
        self.base + self.grow * (self.since as f32 + t)
    }
}

/// One oscillator: its place in its cycle, its own [`Line`], and what it last
/// left there.
#[derive(Clone)]
pub struct Tone {
    pub phase: u32,
    pub line: Line,
    /// Something is being played on it, and how many samples until the line is
    /// certainly empty once it is not.
    sounding: bool,
    left: usize,
    /// The level and the slope the line is at, so that whatever has changed
    /// since (the volume, the duty, the wave, the note) is drawn as a change.
    level: f32,
    slope: f32,
}

/// A smaller difference than this between one stretch and the next is
/// arithmetic, not a change.
const NOTHING: f32 = 1e-6;

impl Tone {
    pub const SILENT: Tone = Tone {
        phase: 0,
        line: Line::SILENT,
        sounding: false,
        left: 0,
        level: 0.0,
        slope: 0.0,
    };

    /// Come in at `level` and `slope`, drawing whatever jump that is from where
    /// the last stretch ended.
    fn meet(&mut self, k: &Kernel, level: f32, slope: f32) {
        self.sounding = true;
        self.left = TAPS * 2;
        let by = level - self.level;
        if by.abs() > NOTHING {
            self.line.jump(k, by);
        }
        let by = slope - self.slope;
        if by.abs() > NOTHING * 1e-2 {
            self.line.bend(k, by);
        }
    }

    fn leave(&mut self, level: f32, slope: f32) {
        self.level = level;
        self.slope = slope;
    }

    /// Whether there is nothing left of it to hear.
    pub fn is_clear(&self) -> bool {
        self.left == 0
    }

    /// Add the next `n` samples of it to `out`.
    pub fn take(&mut self, n: usize, out: &mut [f32]) {
        self.line.take(n, |i, y| out[i] += y);
        if !self.sounding {
            self.left = self.left.saturating_sub(n);
        }
    }

    /// Draw `n` samples of `wave`.
    pub fn run(&mut self, k: &Kernel, n: usize, inc: u32, wave: Wave, gain: Gain) {
        let inc = inc.max(1);
        match wave {
            _ if gain.silent() => self.rest(k, n, inc),
            Wave::Off => self.rest(k, n, inc),
            Wave::Pulse { width, grow } => self.pulse(k, n, inc, (width, grow), gain),
            Wave::Steps(s) if s.climb.is_empty() => self.flat(k, n, inc, s, gain),
            Wave::Steps(s) => self.sloped(k, n, inc, s, gain),
            Wave::Gated(..) => {
                let mut off = Tone::SILENT;
                let mute = (Wave::Off, 1, Gain::default());
                let alone = Link::default();
                pair(k, n, (self, (wave, inc, gain)), (&mut off, mute), alone);
            }
        }
    }

    /// Go round without being heard.
    pub fn rest(&mut self, k: &Kernel, n: usize, inc: u32) {
        if std::mem::take(&mut self.sounding) {
            self.meet(k, 0.0, 0.0);
            self.leave(0.0, 0.0);
            self.sounding = false;
        }
        self.phase = self.phase.wrapping_add(inc.wrapping_mul(n as u32));
    }

    fn pulse(&mut self, k: &Kernel, n: usize, inc: u32, (width, grow): (u32, i32), gain: Gain) {
        let inc = i64::from(inc);
        let level = |up: bool| {
            if up {
                1.0 + gain.lift
            } else {
                -1.0 + gain.lift
            }
        };
        let mut phase = i64::from(self.phase);
        let mut width = i64::from(width);
        let grow = i64::from(grow);
        // A width that moves meets the phase a little sooner or later.
        let close = 1.0 / (inc - grow).max(1) as f32;
        let each = 1.0 / inc as f32;
        let mut up = phase < width;
        self.meet(k, level(up) * gain.at(0.0), 0.0);
        for i in 0..n {
            let x = i as f32;
            self.line.level(n)[i] += level(up) * gain.at(x);
            let next = phase + inc;
            let reach = width + grow;
            if up && next >= reach {
                let t = ((width - phase) as f32 * close).clamp(0.0, 1.0);
                self.line.step(k, i, t, -2.0 * gain.at(x + t));
                up = false;
            }
            phase = next;
            width = reach;
            if phase >= CYCLE {
                phase -= CYCLE;
                let t = 1.0 - phase as f32 * each;
                if !up && width > 0 {
                    self.line.step(k, i, t, 2.0 * gain.at(x + t));
                    up = true;
                    // The whole of a narrow pulse inside one sample.
                    if phase >= width {
                        let t = (t + width as f32 * each).min(1.0);
                        self.line.step(k, i, t, -2.0 * gain.at(x + t));
                        up = false;
                    }
                }
            }
        }
        self.phase = phase as u32;
        self.leave(level(up) * gain.at(n as f32), 0.0);
    }

    fn flat(&mut self, k: &Kernel, n: usize, inc: u32, s: Steps, gain: Gain) {
        let steps = s.from.len() as u64;
        // A place among the steps: which one, and how far through it in 32 bits.
        let per = steps * u64::from(inc);
        let each = 1.0 / per as f32;
        let whole = steps << 32;
        let mut at = u64::from(self.phase) * steps;
        let mut which = (at >> 32) as usize;
        let mut level = s.from[which] + gain.lift;
        self.meet(k, level * gain.at(0.0), 0.0);
        for i in 0..n {
            let x = i as f32;
            self.line.level(n)[i] += level * gain.at(x);
            let next = at + per;
            let last = (next >> 32) as usize;
            while which < last {
                which += 1;
                let to = s.from[which % s.from.len()] + gain.lift;
                if to != level {
                    let t = (((which as u64) << 32) - at) as f32 * each;
                    self.line.step(k, i, t, (to - level) * gain.at(x + t));
                    level = to;
                }
            }
            at = next;
            if at >= whole {
                at -= whole;
                which = (at >> 32) as usize;
            }
        }
        self.phase = self.phase.wrapping_add(inc.wrapping_mul(n as u32));
        self.leave(level * gain.at(n as f32), 0.0);
    }

    fn sloped(&mut self, k: &Kernel, n: usize, inc: u32, s: Steps, gain: Gain) {
        const PART: f32 = 1.0 / CYCLE as f32;
        let steps = s.from.len() as u64;
        let per = steps * u64::from(inc);
        let each = 1.0 / per as f32;
        // Steps a sample: a step's climb times this is its slope.
        let pace = per as f32 * PART;
        let whole = steps << 32;
        let mut at = u64::from(self.phase) * steps;
        let mut which = (at >> 32) as usize;
        let level = |which: usize, at: u64| {
            s.from[which] + s.climb[which] * ((at as u32) as f32 * PART) + gain.lift
        };
        let slope = |which: usize, x: f32| s.climb[which] * pace * gain.at(x);
        self.meet(k, level(which, at) * gain.at(0.0), slope(which, 0.0));
        for i in 0..n {
            let x = i as f32;
            self.line.level(n)[i] += level(which, at) * gain.at(x);
            let next = at + per;
            let last = (next >> 32) as usize;
            while which < last {
                let (a, b) = (which % s.from.len(), (which + 1) % s.from.len());
                which += 1;
                let t = (((which as u64) << 32) - at) as f32 * each;
                let by = s.from[b] - (s.from[a] + s.climb[a]);
                if by.abs() > NOTHING {
                    self.line.step(k, i, t, by * gain.at(x + t));
                }
                let by = (s.climb[b] - s.climb[a]) * pace;
                self.line.corner(k, i, t, by * gain.at(x + t));
            }
            at = next;
            if at >= whole {
                at -= whole;
                which = (at >> 32) as usize;
            }
        }
        self.phase = self.phase.wrapping_add(inc.wrapping_mul(n as u32));
        let end = n as f32;
        self.leave(level(which, at) * gain.at(end), slope(which, end));
    }
}

/// What the second oscillator does to the first.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Link {
    /// The first starts its cycle again whenever the second does.
    pub sync: bool,
    pub kind: Meeting,
}

/// How the two are put together before they are heard.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Meeting {
    #[default]
    Apart,
    /// The first is upside down in the second half of the second's cycle: the
    /// SID's ring modulation, which flips a triangle by the other's top bit.
    Ring,
    /// The first is as loud as the second's level: a tone through the AY's
    /// envelope.
    Through,
}

impl Link {
    pub fn is_any(self) -> bool {
        self.sync || self.kind != Meeting::Apart
    }
}

/// One oscillator being walked an edge at a time.
struct Walk<'a> {
    wave: Wave<'a>,
    /// Where in its cycle the sample began, which is before nothing if it has
    /// started again since.
    phase: i64,
    inc: i64,
    /// Samples in one unit of phase.
    each: f64,
    /// The step it is on, counted from the start of the cycle.
    step: i64,
    /// Below the gating pulse's width.
    open: bool,
    /// In the second half of the cycle.
    half: bool,
    /// Whether anybody needs telling about the half.
    halves: bool,
}

impl<'a> Walk<'a> {
    fn new(tone: &Tone, wave: Wave<'a>, inc: u32, halves: bool) -> Self {
        let inc = i64::from(inc.max(1));
        let mut w = Self {
            wave,
            phase: i64::from(tone.phase),
            inc,
            each: 1.0 / inc as f64,
            step: 0,
            open: true,
            half: false,
            halves,
        };
        w.stand();
        w
    }

    /// How many steps there are, and the width of the gate.
    fn shape(&self) -> (i64, i64) {
        match self.wave {
            Wave::Off => (1, CYCLE),
            Wave::Pulse { width, .. } => (1, i64::from(width)),
            Wave::Steps(s) => (s.from.len() as i64, CYCLE),
            Wave::Gated(s, width) => (s.from.len() as i64, i64::from(width)),
        }
    }

    /// Work out which step the phase is on.
    fn stand(&mut self) {
        let (n, width) = self.shape();
        self.step = (self.phase * n) >> 32;
        self.open = self.phase < width;
        self.half = self.phase >= CYCLE / 2;
    }

    /// When the next thing happens to it, in samples from this one.
    fn next(&self) -> f64 {
        let (n, width) = self.shape();
        let mut at = if n == 1 {
            CYCLE
        } else {
            // Rounded up, so that at that phase the step really is the next.
            (((self.step + 1) << 32) + n - 1) / n
        };
        if self.open && width < CYCLE {
            at = at.min(width);
        }
        if self.halves && !self.half {
            at = at.min(CYCLE / 2);
        }
        (at - self.phase) as f64 * self.each
    }

    /// Do it. Whether the cycle began again.
    fn cross(&mut self, t: f64) -> bool {
        // The phase it happens at, from the time, to the nearest unit: the
        // same arithmetic as `next`, so it lands on what was asked for.
        let here = self.phase + (t * self.inc as f64).round() as i64;
        let (n, width) = self.shape();
        if here >= CYCLE {
            self.phase -= CYCLE;
            self.step = 0;
            self.open = width > 0;
            self.half = false;
            return true;
        }
        if n > 1 {
            self.step = self.step.max((here * n) >> 32).min(n - 1);
        }
        self.open = self.open && here < width;
        self.half = self.half || here >= CYCLE / 2;
        false
    }

    /// Begin the cycle again at `t`.
    fn restart(&mut self, t: f64) {
        self.phase = -((t * self.inc as f64) as i64);
        let (_, width) = self.shape();
        self.step = 0;
        self.open = width > 0;
        self.half = false;
    }

    /// Its level and its slope at `t`.
    fn value(&self, t: f64) -> (f32, f32) {
        let steps = |s: &Steps| {
            let k = (self.step as usize).min(s.from.len() - 1);
            let Some(climb) = s.climb.get(k) else {
                return (s.from[k], 0.0);
            };
            let n = s.from.len() as f64;
            let at = (self.phase as f64 + t * self.inc as f64) * n / CYCLE as f64;
            let through = (at - k as f64).clamp(0.0, 1.0) as f32;
            let pace = (self.inc as f64 * n / CYCLE as f64) as f32;
            (s.from[k] + climb * through, climb * pace)
        };
        match &self.wave {
            Wave::Off => (0.0, 0.0),
            Wave::Pulse { .. } => (if self.open { 1.0 } else { -1.0 }, 0.0),
            Wave::Steps(s) => steps(s),
            Wave::Gated(s, _) if self.open => steps(s),
            Wave::Gated(..) => (-1.0, 0.0),
        }
    }
}

/// One of the two in [`pair`]: what it plays, how fast and how loud.
pub type Part<'a> = (Wave<'a>, u32, Gain);

/// Draw `n` samples of two oscillators, the second doing `link` to the first.
/// Both are drawn on the first one's line.
pub fn pair(
    k: &Kernel,
    n: usize,
    (a, (wave_a, inc_a, ga)): (&mut Tone, Part),
    (b, (wave_b, inc_b, gb)): (&mut Tone, Part),
    link: Link,
) {
    let ring = link.kind == Meeting::Ring;
    let mut wa = Walk::new(a, wave_a, inc_a, false);
    let mut wb = Walk::new(b, wave_b, inc_b, ring);
    let quiet_b = matches!(wave_b, Wave::Off);
    // What is on the line `t` after sample `x`: both of them together, its
    // level and its slope.
    let mixed = |wa: &Walk, wb: &Walk, x: usize, t: f64| {
        let (va, da) = wa.value(t);
        let (vb, db) = wb.value(t);
        let (v, d) = match link.kind {
            Meeting::Apart => (va, da),
            Meeting::Ring if wb.half => (-va, -da),
            Meeting::Ring => (va, da),
            Meeting::Through if quiet_b => (va, da),
            Meeting::Through => {
                // Both as how far up from the bottom they are.
                let (x, y) = ((va + 1.0) * 0.5, (vb + 1.0) * 0.5);
                (2.0 * x * y - 1.0, da * y + db * x)
            }
        };
        let t = x as f32 + t as f32;
        let (ha, hb) = (ga.at(t), gb.at(t));
        let own = if quiet_b { 0.0 } else { vb + gb.lift };
        ((v + ga.lift) * ha + own * hb, d * ha + db * hb)
    };
    // What the second had on a line of its own moves to this one.
    b.rest(k, 0, 1);
    let (level, slope) = mixed(&wa, &wb, 0, 0.0);
    a.meet(k, level, slope);
    for i in 0..n {
        let (level, _) = mixed(&wa, &wb, i, 0.0);
        a.line.level(n)[i] += level;
        let mut t = 0.0f64;
        loop {
            let (ta, tb) = (wa.next(), wb.next());
            let at = ta.min(tb);
            // What falls on the next sample itself belongs to this one, as
            // it does to the plain waves: nobody else would see it.
            if at > 1.0 {
                break;
            }
            let at = at.max(t);
            let (l0, s0) = mixed(&wa, &wb, i, at);
            if ta <= tb {
                wa.cross(at);
            }
            if tb <= ta && wb.cross(at) && link.sync {
                wa.restart(at);
            }
            let (l1, s1) = mixed(&wa, &wb, i, at);
            if (l1 - l0).abs() > NOTHING {
                a.line.step(k, i, at as f32, l1 - l0);
            }
            if s1 != s0 {
                a.line.corner(k, i, at as f32, s1 - s0);
            }
            t = at;
        }
        wa.phase += wa.inc;
        wb.phase += wb.inc;
    }
    let (level, slope) = mixed(&wa, &wb, n, 0.0);
    a.leave(level, slope);
    a.phase = wa.phase as u32;
    b.phase = wb.phase as u32;
}
