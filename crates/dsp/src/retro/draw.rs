//! **What is drawn by hand**: the waves, the shapes of the two LFOs, and the
//! sequences a tracker would call an instrument's macros.
//!
//! None of it is a parameter: it is a few hundred small whole numbers. They
//! are kept in the project as the plugin's state (the same place a hosted
//! plugin's goes), in the compact form [`Drawing::to_bytes`] writes, so undo,
//! presets, duplicating, pasting into another project and autosave treat them
//! as they treat any patch. The audio thread is never given a [`Drawing`]. It
//! gets a [`Bank`], the same thing worked out ready to play, made on the thread
//! that did the drawing and handed over whole.
//!
//! The tools an editor offers ([`Tool`], [`Wave::regrid`]) are here too, so
//! that a preset, a test and the mouse all draw with the same hand.

use super::tone::Table;

/// Most waves in a drawing, and the sizes one can be.
pub const WAVES: usize = 32;
pub const SIZES: (usize, usize) = (4, 256);
/// Most points in an LFO's shape.
pub const POINTS: usize = 64;
/// An LFO's point goes this far either way.
pub const REACH: i8 = 64;
/// Most steps in a sequence.
pub const STEPS: usize = 128;

/// One cycle drawn on a grid: so many steps across, so many levels high.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Wave {
    /// 1 to 8: a level is `0..1 << bits`.
    pub bits: u8,
    pub steps: Vec<u8>,
}

impl Wave {
    pub fn top(&self) -> u8 {
        ((1u16 << self.bits.clamp(1, 8)) - 1) as u8
    }

    /// The wave `f` is (0 to 1 in, -1 to 1 out), on a grid.
    pub fn of(size: usize, bits: u8, f: impl Fn(f32) -> f32) -> Wave {
        let mut w = Wave {
            bits: bits.clamp(1, 8),
            steps: vec![0; size.clamp(SIZES.0, SIZES.1)],
        };
        w.draw(|x, _| f(x));
        w
    }

    /// From the hexadecimal digits trackers write their waves in.
    pub fn hex(digits: &str) -> Wave {
        let steps = digits
            .chars()
            .filter_map(|c| c.to_digit(16))
            .map(|d| d as u8);
        Wave {
            bits: 4,
            steps: steps.collect(),
        }
    }

    /// Step `k` as it is heard, -1 to 1.
    pub fn level(&self, k: usize) -> f32 {
        f32::from(self.steps[k]) * 2.0 / f32::from(self.top()) - 1.0
    }

    /// The nearest level to `y`.
    pub fn nearest(&self, y: f32) -> u8 {
        let top = f32::from(self.top());
        ((y.clamp(-1.0, 1.0) + 1.0) * 0.5 * top).round() as u8
    }

    /// Put every step where `f` says, given how far round its middle is and
    /// where it was.
    pub fn draw(&mut self, f: impl Fn(f32, f32) -> f32) {
        let n = self.steps.len();
        for k in 0..n {
            let x = (k as f32 + 0.5) / n as f32;
            self.steps[k] = self.nearest(f(x, self.level(k)));
        }
    }

    /// The same wave on another grid. Fewer steps take the mean of what they
    /// cover; more repeat what was there.
    pub fn regrid(&self, size: usize, bits: u8) -> Wave {
        let size = size.clamp(SIZES.0, SIZES.1);
        let old = self.steps.len();
        let mut new = Wave {
            bits: bits.clamp(1, 8),
            steps: vec![0; size],
        };
        for k in 0..size {
            let (a, b) = (k * old, (k + 1) * old);
            let mut sum = 0.0;
            for j in a / size..b.div_ceil(size) {
                let over = b.min((j + 1) * size) - a.max(j * size);
                sum += self.level(j) * over as f32;
            }
            new.steps[k] = new.nearest(sum / old as f32);
        }
        new
    }
}

/// What can be done to a wave or a shape in one go.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Sine,
    Triangle,
    Saw,
    Square,
    /// Every step anywhere.
    Random,
    /// Each step drawn towards its neighbours.
    Smooth,
    /// As tall as there is room for, and in the middle.
    Normalise,
    /// Round by one step either way.
    Left,
    Right,
    Invert,
    Reverse,
}

impl Tool {
    pub const ALL: [Tool; 11] = [
        Tool::Sine,
        Tool::Triangle,
        Tool::Saw,
        Tool::Square,
        Tool::Random,
        Tool::Smooth,
        Tool::Normalise,
        Tool::Left,
        Tool::Right,
        Tool::Invert,
        Tool::Reverse,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Sine => "Sine",
            Tool::Triangle => "Triangle",
            Tool::Saw => "Saw",
            Tool::Square => "Square",
            Tool::Random => "Random",
            Tool::Smooth => "Smooth",
            Tool::Normalise => "Normalise",
            Tool::Left => "Shift left",
            Tool::Right => "Shift right",
            Tool::Invert => "Upside down",
            Tool::Reverse => "Backwards",
        }
    }

    /// Do it to levels from -1 to 1. `seed` is what [`Random`](Tool::Random)
    /// is drawn from.
    pub fn apply(self, y: &mut [f32], seed: u32) {
        let n = y.len();
        if n == 0 {
            return;
        }
        let mut each = |f: &dyn Fn(f32) -> f32| {
            for (k, y) in y.iter_mut().enumerate() {
                *y = f((k as f32 + 0.5) / n as f32);
            }
        };
        match self {
            Tool::Sine => each(&sine),
            Tool::Triangle => each(&triangle),
            Tool::Saw => each(&|x| 2.0 * x - 1.0),
            Tool::Square => each(&|x| if x < 0.5 { 1.0 } else { -1.0 }),
            Tool::Random => {
                let mut dice = seed.wrapping_mul(0x9e37_79b9) | 1;
                for y in y {
                    dice ^= dice << 13;
                    dice ^= dice >> 17;
                    dice ^= dice << 5;
                    *y = (dice >> 8) as f32 * (2.0 / 16_777_215.0) - 1.0;
                }
            }
            Tool::Smooth => {
                let was = y.to_vec();
                for k in 0..n {
                    let (a, b) = (was[(k + n - 1) % n], was[(k + 1) % n]);
                    y[k] = was[k] * 0.5 + (a + b) * 0.25;
                }
            }
            Tool::Normalise => {
                let low = y.iter().copied().fold(f32::MAX, f32::min);
                let high = y.iter().copied().fold(f32::MIN, f32::max);
                if high - low > 1e-6 {
                    for y in y {
                        *y = (*y - low) / (high - low) * 2.0 - 1.0;
                    }
                }
            }
            Tool::Left => y.rotate_left(1),
            Tool::Right => y.rotate_right(1),
            Tool::Invert => y.iter_mut().for_each(|y| *y = -*y),
            Tool::Reverse => y.reverse(),
        }
    }

    /// Do it to a wave, keeping to its grid.
    pub fn on_wave(self, w: &mut Wave, seed: u32) {
        let mut y: Vec<f32> = (0..w.steps.len()).map(|k| w.level(k)).collect();
        self.apply(&mut y, seed);
        for (k, y) in y.iter().enumerate() {
            w.steps[k] = w.nearest(*y);
        }
    }

    /// Do it to an LFO's shape.
    pub fn on_shape(self, points: &mut [i8], seed: u32) {
        let reach = f32::from(REACH);
        let mut y: Vec<f32> = points.iter().map(|p| f32::from(*p) / reach).collect();
        self.apply(&mut y, seed);
        for (p, y) in points.iter_mut().zip(y) {
            *p = (y * reach).round().clamp(-reach, reach) as i8;
        }
    }
}

/// A wave from its own sine upwards: what the drawn shapes start from.
pub fn sine(x: f32) -> f32 {
    (x * std::f32::consts::TAU).sin()
}

/// Up, down past the middle and back.
pub fn triangle(x: f32) -> f32 {
    let x = (x + 0.25).fract();
    1.0 - (x * 4.0 - 2.0).abs()
}

/// What a sequence moves. The order is the order in a file: add at the end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Lane {
    /// 0 to 64, of the note's own level.
    Volume,
    /// Semitones from the note, or (fixed) from middle C.
    Arpeggio,
    /// Sixteenths of a semitone; or, running, so much more each step.
    Pitch,
    /// Oscillator A's duty, in sixteenths less one, or which drawn wave.
    Wave,
    /// Places along the chip's table of noise rates, or semitones.
    Noise,
    /// Which sources are heard: 1 for A, 2 for B and 4 for the noise, added.
    Mix,
    /// The filter's cutoff, in eighths of an octave.
    Filter,
}

pub const LANES: usize = 7;

impl Lane {
    pub const ALL: [Lane; LANES] = [
        Lane::Volume,
        Lane::Arpeggio,
        Lane::Pitch,
        Lane::Wave,
        Lane::Noise,
        Lane::Mix,
        Lane::Filter,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Lane::Volume => "Volume",
            Lane::Arpeggio => "Arpeggio",
            Lane::Pitch => "Pitch",
            Lane::Wave => "Duty / wave",
            Lane::Noise => "Noise",
            Lane::Mix => "Mix",
            Lane::Filter => "Filter",
        }
    }

    /// The lowest and highest a step can be, and where an empty one is drawn.
    pub fn span(self) -> (i8, i8, i8) {
        match self {
            Lane::Volume => (0, 64, 64),
            Lane::Arpeggio => (-48, 48, 0),
            Lane::Pitch => (-64, 64, 0),
            Lane::Wave => (0, 31, 0),
            Lane::Noise => (-48, 48, 0),
            Lane::Mix => (0, 7, 1),
            Lane::Filter => (-64, 64, 0),
        }
    }

    /// What its other mode is called, for the two that have one.
    pub fn other_mode(self) -> Option<&'static str> {
        match self {
            Lane::Arpeggio => Some("Fixed notes"),
            Lane::Pitch => Some("Adds up"),
            _ => None,
        }
    }
}

/// One sequence. It moves on every `speed` ticks, and it stops at its last step
/// unless it has somewhere to go.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Sequence {
    pub steps: Vec<i8>,
    /// Where it goes back to from its end (or from its release point, while
    /// the key is down).
    pub repeat: Option<u8>,
    /// Where it waits for the key to come up, and goes on from when it does.
    pub release: Option<u8>,
    /// Ticks a step, 1 or more.
    pub speed: u8,
    /// Arpeggio: the steps are notes, whatever was played. Pitch: each step
    /// moves on from the last.
    pub other: bool,
}

impl Default for Sequence {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            repeat: None,
            release: None,
            speed: 1,
            other: false,
        }
    }
}

impl Sequence {
    pub fn of(steps: &[i8]) -> Self {
        Self {
            steps: steps.to_vec(),
            ..Self::default()
        }
    }
    pub fn repeat(mut self, at: u8) -> Self {
        self.repeat = Some(at);
        self
    }
    pub fn release(mut self, at: u8) -> Self {
        self.release = Some(at);
        self
    }
    pub fn speed(mut self, ticks: u8) -> Self {
        self.speed = ticks;
        self
    }
    pub fn other(mut self) -> Self {
        self.other = true;
        self
    }
}

/// Everything drawn for one instrument.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Drawing {
    pub waves: Vec<Wave>,
    /// One for each LFO: points from [`-REACH`](REACH) to `REACH`.
    pub shapes: [Vec<i8>; 2],
    pub lanes: [Sequence; LANES],
}

impl Default for Drawing {
    /// Eight plain waves at the Game Boy's size, two sines and no sequences.
    fn default() -> Self {
        let w = |f: &dyn Fn(f32) -> f32| Wave::of(32, 4, f);
        let shape = |f: fn(f32) -> f32| {
            (0..32)
                .map(|k| (f(k as f32 / 32.0) * f32::from(REACH)).round() as i8)
                .collect::<Vec<i8>>()
        };
        Self {
            waves: vec![
                w(&triangle),
                w(&|x| 2.0 * x - 1.0),
                w(&sine),
                w(&|x| if x < 0.5 { 1.0 } else { -1.0 }),
                // A fifth organ stop, a bass with an edge, a reed and a bell.
                w(&|x| 0.6 * sine(x) + 0.4 * sine(2.0 * x)),
                w(&|x| 0.75 * triangle(x) + 0.25 * if x < 0.25 { 1.0 } else { -1.0 }),
                w(&|x| 0.5 * sine(x) + 0.3 * sine(3.0 * x) + 0.2 * sine(5.0 * x)),
                w(&|x| 0.55 * sine(x) + 0.45 * sine(7.0 * x)),
            ],
            shapes: [shape(sine), shape(sine)],
            lanes: Default::default(),
        }
    }
}

const MAGIC: &[u8; 4] = b"CHIP";
const VERSION: u8 = 1;
/// No loop, and no release.
const NONE: u8 = 255;

impl Drawing {
    pub fn lane(&self, lane: Lane) -> &Sequence {
        &self.lanes[lane as usize]
    }

    pub fn lane_mut(&mut self, lane: Lane) -> &mut Sequence {
        &mut self.lanes[lane as usize]
    }

    /// The form it is kept in: a tag, a length and so many bytes, over and
    /// over, so that an older reader can step over what it does not know.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1024);
        out.extend_from_slice(MAGIC);
        out.push(VERSION);
        let mut put = |tag: u8, head: &[u8], body: &mut dyn Iterator<Item = u8>| {
            out.push(tag);
            let at = out.len();
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(head);
            out.extend(body);
            let n = (out.len() - at - 2) as u16;
            out[at..at + 2].copy_from_slice(&n.to_le_bytes());
        };
        for w in &self.waves {
            put(b'W', &[w.bits], &mut w.steps.iter().copied());
        }
        for (n, s) in self.shapes.iter().enumerate() {
            put(b'S', &[n as u8], &mut s.iter().map(|p| *p as u8));
        }
        for (n, s) in self.lanes.iter().enumerate() {
            if *s == Sequence::default() {
                continue;
            }
            let head = [
                n as u8,
                s.speed,
                s.repeat.unwrap_or(NONE),
                s.release.unwrap_or(NONE),
                u8::from(s.other),
            ];
            put(b'L', &head, &mut s.steps.iter().map(|p| *p as u8));
        }
        out
    }

    /// Read it back. `None` if it is not one of these; anything in it that
    /// makes no sense is brought into range rather than refused.
    pub fn from_bytes(bytes: &[u8]) -> Option<Drawing> {
        let mut rest = bytes.strip_prefix(MAGIC)?;
        rest = rest.get(1..)?;
        let plain = Drawing::default();
        let mut d = Drawing {
            waves: Vec::new(),
            ..plain.clone()
        };
        while let [tag, a, b, more @ ..] = rest {
            let n = u16::from_le_bytes([*a, *b]) as usize;
            let (body, after) = more.split_at_checked(n)?;
            rest = after;
            match (tag, body) {
                (b'W', [bits, steps @ ..]) if d.waves.len() < WAVES => {
                    d.waves.push(Wave {
                        bits: *bits,
                        steps: steps.to_vec(),
                    });
                }
                (b'S', [which, points @ ..]) => {
                    if let Some(s) = d.shapes.get_mut(*which as usize) {
                        *s = points.iter().map(|p| *p as i8).collect();
                    }
                }
                (b'L', [which, speed, repeat, release, other, steps @ ..]) => {
                    if let Some(s) = d.lanes.get_mut(*which as usize) {
                        *s = Sequence {
                            steps: steps.iter().map(|p| *p as i8).collect(),
                            repeat: Some(*repeat).filter(|r| *r != NONE),
                            release: Some(*release).filter(|r| *r != NONE),
                            speed: *speed,
                            other: *other != 0,
                        };
                    }
                }
                _ => {}
            }
        }
        if d.waves.is_empty() {
            d.waves = plain.waves;
        }
        d.tidy();
        Some(d)
    }

    /// Bring everything into range, so that nothing after this need ask.
    pub fn tidy(&mut self) {
        self.waves.truncate(WAVES);
        if self.waves.is_empty() {
            self.waves.push(Wave::of(32, 4, triangle));
        }
        for w in &mut self.waves {
            w.bits = w.bits.clamp(1, 8);
            let last = w.steps.last().copied().unwrap_or(0);
            let size = w.steps.len().clamp(SIZES.0, SIZES.1);
            w.steps.resize(size, last);
            let top = w.top();
            w.steps.iter_mut().for_each(|s| *s = (*s).min(top));
        }
        for s in &mut self.shapes {
            s.truncate(POINTS);
            if s.is_empty() {
                s.push(0);
            }
            s.iter_mut().for_each(|p| *p = (*p).clamp(-REACH, REACH));
        }
        for (lane, s) in Lane::ALL.into_iter().zip(&mut self.lanes) {
            let (low, high, _) = lane.span();
            s.steps.truncate(STEPS);
            s.steps.iter_mut().for_each(|p| *p = (*p).clamp(low, high));
            s.speed = s.speed.max(1);
            let n = s.steps.len() as u8;
            s.repeat = s.repeat.filter(|at| *at < n);
            s.release = s.release.filter(|at| *at < n);
        }
    }
}

/// A [`Drawing`] ready to be played.
pub struct Bank {
    /// Each wave stepped, and each with its corners cut.
    pub waves: Vec<[Table; 2]>,
    pub shapes: [Vec<f32>; 2],
    pub lanes: [Sequence; LANES],
}

impl Bank {
    pub fn new(drawing: &Drawing) -> Bank {
        let mut d = drawing.clone();
        d.tidy();
        let reach = f32::from(REACH);
        Bank {
            waves: d
                .waves
                .iter()
                .map(|w| {
                    let y: Vec<f32> = (0..w.steps.len()).map(|k| w.level(k)).collect();
                    [Table::of(&y, false), Table::of(&y, true)]
                })
                .collect(),
            shapes: d
                .shapes
                .map(|s| s.iter().map(|p| f32::from(*p) / reach).collect()),
            lanes: d.lanes,
        }
    }

    /// Wave `n`, or the last there is.
    pub fn wave(&self, n: usize, smooth: bool) -> &Table {
        &self.waves[n.min(self.waves.len() - 1)][usize::from(smooth)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_reads_back_as_it_was_written() {
        let mut d = Drawing::default();
        d.waves.push(Wave::of(64, 6, |x| x));
        d.waves.push(Wave::of(256, 8, sine));
        d.shapes[1] = vec![-64, 0, 64, 5];
        *d.lane_mut(Lane::Arpeggio) = Sequence::of(&[0, 4, 7, -12]).repeat(0);
        *d.lane_mut(Lane::Volume) = Sequence::of(&[64, 40, 20, 0]).release(2).speed(3);
        *d.lane_mut(Lane::Pitch) = Sequence::of(&[1]).other();
        let bytes = d.to_bytes();
        assert!(bytes.len() < 1200, "{} bytes", bytes.len());
        assert_eq!(Drawing::from_bytes(&bytes), Some(d));
    }

    #[test]
    fn a_damaged_one_is_refused_or_put_right_and_never_believed() {
        assert_eq!(Drawing::from_bytes(b"something else"), None);
        assert_eq!(Drawing::from_bytes(b""), None);
        let good = Drawing::default().to_bytes();
        for n in 5..good.len() {
            // Cut anywhere: either nothing, or something that can be played.
            if let Some(d) = Drawing::from_bytes(&good[..n]) {
                let _ = Bank::new(&d);
            }
            let mut bad = good.clone();
            bad[n] ^= 0xff;
            if let Some(d) = Drawing::from_bytes(&bad) {
                let mut again = d.clone();
                again.tidy();
                assert_eq!(again, d);
                let _ = Bank::new(&d);
            }
        }
    }

    #[test]
    fn a_wave_on_another_grid_is_the_same_wave() {
        let w = Wave::of(32, 4, sine);
        assert_eq!(w.regrid(32, 4), w);
        // Twice as many steps say the same thing twice; back again, once.
        assert_eq!(w.regrid(64, 4).regrid(32, 4), w);
        let coarse = Wave::of(64, 8, sine).regrid(16, 8);
        for k in 0..16 {
            let want = sine((k as f32 + 0.5) / 16.0);
            assert!((coarse.level(k) - want).abs() < 0.03);
        }
    }

    #[test]
    fn the_tools_keep_to_the_grid() {
        for tool in Tool::ALL {
            let mut w = Wave::of(28, 3, sine);
            tool.on_wave(&mut w, 7);
            assert!(w.steps.iter().all(|s| *s <= 7), "{tool:?}");
            let mut p = [0i8, 10, -20, 64];
            tool.on_shape(&mut p, 7);
            assert!(p.iter().all(|p| p.unsigned_abs() <= 64), "{tool:?}");
        }
    }
}
