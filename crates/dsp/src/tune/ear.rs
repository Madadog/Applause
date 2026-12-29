//! **What pitch is being sung**, and whether any is.
//!
//! In two steps. First which period it is: the last forty milliseconds, at a
//! quarter of the rate, are compared with themselves moved along by every
//! period there might be, all at once through a Fourier transform, and the
//! likeness is measured so that a perfect match is 1 whatever the loudness (the
//! normalised square difference of P. McLeod and G. Wyvill, "A smarter way to
//! find pitch", ICMC 2005). A sung vowel matches itself at two and three
//! periods as well as at one, and nearly at half of one where a formant sits on
//! the second harmonic; so what is followed from moment to moment is not the
//! best match but the cheapest path through all of the good ones, in which a
//! jump costs something and so does starting and stopping (after D. Talkin,
//! "A robust algorithm for pitch tracking", 1995). That is also what decides
//! between voiced and not, and why it does not flicker.
//!
//! Then exactly how long the period is: the same comparison at the full rate
//! over a few samples either side of it, on no more sound than two periods or
//! so, at four places round the moment asked about. A glide or a vibrato is
//! followed and not averaged, and a cent is a twentieth of a sample.

use super::tape::Tape;
use crate::effects::common::{biquad_coeffs, Biquad, FilterMode};
use crate::fft::Real;
use crate::parts::wide::{on_path, Eight, Path};

/// How many good periods are followed at once.
const MOST: usize = 8;
/// What a jump of an octave costs, in likeness.
const JUMP: f32 = 0.35;
/// What an octave down costs by itself: the shortest period that matches is
/// the period.
const LOW: f32 = 0.035;
/// How unlike itself a sound may be before it is taken for one without a pitch.
const HOARSE: f32 = 0.33;
/// What it costs to begin or to end one.
const CHANGE: f32 = 0.09;
/// The lowest voice that is heard, however little of what comes after may be
/// looked at.
const LOWEST: f32 = 65.0;
/// Quieter than this, −74 dB, is not singing.
const QUIET: f32 = 2e-4;

/// Where round the moment asked about the pitch is measured, in parts of a hop.
pub const PLACES: [f64; 4] = [-0.5, 0.0, 0.5, 1.0];

/// What was heard at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Heard {
    pub voiced: bool,
    /// The likeness of one period to the next, 0 to 1.
    pub clear: f32,
    /// Hz at each of [`PLACES`], where it is voiced.
    pub hz: [f32; 4],
    /// The root mean square of the sound about there, under 3 kHz.
    pub level: f32,
}

#[derive(Clone, Copy, Default)]
struct Way {
    /// In samples of the slow copy.
    lag: f32,
    like: f32,
    cost: f32,
}

pub struct Ear {
    rate: f32,
    /// Samples after the moment asked about that may be looked at, and before
    /// it: as many, or enough for the lowest voice if that is more.
    look: usize,
    before: usize,
    hop: usize,
    /// Every how many samples the slow copy has one.
    skip: usize,
    /// How many of the slow copy are looked at.
    slow: usize,
    /// The sound without its rumble and hiss, and by how many samples taking the
    /// hiss out makes it late.
    tape: Tape,
    late: i64,
    cuts: [Biquad; 3],
    path: Path,
    fft: Real,
    /// As long as the transform, and as what comes of it.
    long: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    /// Likeness by period.
    like: Vec<f32>,
    ways: [Way; MOST],
    many: usize,
    /// What the path so far costs if there is no pitch now.
    none: f32,
    voiced: bool,
    range: [f32; 2],
    work: [Vec<f32>; 2],
}

impl Ear {
    /// To be asked about moments `look` samples ago, every `hop`.
    pub fn new(rate: f32, look: usize, hop: usize) -> Self {
        let skip = 4 * (rate / 50_000.0).ceil().max(1.0) as usize;
        let before = look.max((rate / (0.46 * LOWEST)) as usize - look);
        let slow = (before + look) / skip;
        let points = (2 * slow).next_power_of_two();
        let q = [0.541_196_1, 1.306_563];
        let mut cuts = [Biquad::default(); 3];
        cuts[0].set(biquad_coeffs(FilterMode::HighPass, rate, 45.0, 0.707, 0.0));
        cuts[1].set(biquad_coeffs(FilterMode::LowPass, rate, 3_000.0, q[0], 0.0));
        cuts[2].set(biquad_coeffs(FilterMode::LowPass, rate, 3_000.0, q[1], 0.0));
        Self {
            rate,
            look,
            before,
            hop,
            skip,
            slow,
            tape: Tape::new(4 * look),
            late: (rate * 2.613 / (std::f32::consts::TAU * 3_000.0)).round() as i64,
            cuts,
            path: Path::best(),
            fft: Real::new(points),
            long: vec![0.0; points],
            re: vec![0.0; points / 2 + 1],
            im: vec![0.0; points / 2 + 1],
            like: vec![0.0; slow],
            ways: [Way::default(); MOST],
            many: 0,
            none: 0.0,
            voiced: false,
            range: [65.0, 1_100.0],
            work: [Vec::with_capacity(1024), Vec::with_capacity(1024)],
        }
    }

    pub fn clear(&mut self) {
        self.tape.clear();
        self.cuts.iter_mut().for_each(Biquad::reset);
        self.forget();
    }

    fn forget(&mut self) {
        (self.many, self.none, self.voiced) = (0, 0.0, false);
    }

    /// Listen for nothing under `low` or over `high`. Under what fits in the
    /// time looked at there is nothing to be heard.
    pub fn set_range(&mut self, low: f32, high: f32) {
        self.range = [low, high];
    }

    /// The lowest pitch it can hear, for how little it is let look at.
    pub fn lowest(&self) -> f32 {
        self.rate / (self.slow as f32 * 0.46 * self.skip as f32)
    }

    /// Take in what comes next, of which the first is sample `at`.
    pub fn hear(&mut self, at: i64, sound: &[f32]) {
        let [x, still] = &mut self.work;
        for (k, piece) in sound.chunks(1024).enumerate() {
            x.clear();
            x.extend_from_slice(piece);
            still.clear();
            still.resize(piece.len(), 0.0);
            Biquad::chain(&mut self.cuts, x, still);
            self.tape.write(at + 1024 * k as i64 - self.late, x);
        }
    }

    /// What was sung at sample `t`, [`look`](Self::new) samples before the last
    /// that was heard.
    pub fn listen(&mut self, t: i64) -> Heard {
        let level = self.compare(t);
        if level < QUIET {
            self.forget();
            return Heard {
                level,
                ..Heard::default()
            };
        }
        let Some(best) = self.follow() else {
            return Heard {
                level,
                clear: self.many_best(),
                ..Heard::default()
            };
        };
        let mut lag = f64::from(best.lag) * self.skip as f64;
        let mut heard = Heard {
            voiced: true,
            clear: best.like,
            level,
            ..Heard::default()
        };
        // The middle first, and the others from there.
        for k in [1, 0, 2, 3] {
            let at = t + (PLACES[k] * self.hop as f64).round() as i64;
            let wide = if k == 1 { self.skip as i64 + 1 } else { 3 };
            let (mut found, like) = self.exactly(at, t, lag, wide);
            // Over several periods of a high voice, a slip of the measure is
            // shared between them.
            let several = (self.look as f64 / 2.0 / found).floor().min(4.0);
            if several >= 2.0 {
                let (all, still) = self.exactly(at, t, found * several, 3);
                if still > 0.8 * like {
                    found = all / several;
                }
            }
            if k == 1 {
                lag = found;
                heard.clear = like;
            }
            heard.hz[k] = (f64::from(self.rate) / found) as f32;
        }
        // A place further than a glide goes in that time is a slip.
        for k in [0, 2, 3] {
            let by = heard.hz[k] / heard.hz[1];
            if !(0.9..1.12).contains(&by) {
                heard.hz[k] = heard.hz[1];
            }
        }
        heard
    }

    fn many_best(&self) -> f32 {
        let all = self.ways[..self.many].iter();
        all.fold(0.0, |m, w| m.max(w.like))
    }

    /// Work out [`like`](Self::like) round `t`. The level there.
    fn compare(&mut self, t: i64) -> f32 {
        let n = self.slow;
        let from = t - self.late - self.before as i64;
        let whole = self.tape.piece(from, n * self.skip);
        let mut mean = 0.0;
        for (to, x) in self.like.iter_mut().zip(whole.iter().step_by(self.skip)) {
            *to = *x;
            mean += *x;
        }
        mean /= n as f32;
        let mut power = 0.0f32;
        for x in &mut self.like[..n] {
            *x -= mean;
            power += *x * *x;
        }
        let level = (power / n as f32).sqrt();
        if level < QUIET {
            return level;
        }
        self.long[..n].copy_from_slice(&self.like[..n]);
        self.long[n..].fill(0.0);
        self.fft.forward(&self.long, &mut self.re, &mut self.im);
        let by = 1.0 / self.long.len() as f32;
        for (r, i) in self.re.iter_mut().zip(&mut self.im) {
            *r = (*r * *r + *i * *i) * by;
            *i = 0.0;
        }
        // How loud each is has no turn to it: the way back is the way there.
        self.fft.back(&self.re, &self.im, &mut self.long);
        let mut both = 2.0 * power;
        let floor = 1e-3 * power;
        self.long[0] = 1.0;
        for lag in 1..n {
            let (a, b) = (self.like[lag - 1], self.like[n - lag]);
            both -= a * a + b * b;
            self.long[lag] = 2.0 * self.long[lag] / both.max(floor);
        }
        self.like[..n].copy_from_slice(&self.long[..n]);
        level
    }

    /// One moment on along the cheapest path: the period, if there is one.
    fn follow(&mut self) -> Option<Way> {
        let slow_rate = self.rate / self.skip as f32;
        let first = (slow_rate / self.range[1]).max(3.0);
        let last = (slow_rate / self.range[0]).min(self.slow as f32 * 0.46);
        let mut now = [Way::default(); MOST];
        let mut many = 0;
        for lag in first.floor() as usize..=last.ceil() as usize {
            let (a, b, c) = (self.like[lag - 1], self.like[lag], self.like[lag + 1]);
            if b < 0.3 || b < a || b <= c {
                continue;
            }
            let bend = a - 2.0 * b + c;
            let off = match bend < 0.0 {
                true => (0.5 * (a - c) / bend).clamp(-0.5, 0.5),
                false => 0.0,
            };
            let like = (b - 0.25 * (a - c) * off).min(1.0);
            let lag = lag as f32 + off;
            if lag < first * 0.97 || lag > last * 1.03 {
                continue;
            }
            let way = Way {
                lag,
                like,
                cost: 1.0 - like + LOW * (lag / first).log2(),
            };
            // The dearest makes room.
            if many < MOST {
                now[many] = way;
                many += 1;
            } else {
                let worst = (0..MOST).max_by(|a, b| now[*a].cost.total_cmp(&now[*b].cost));
                let worst = worst.unwrap_or(0);
                if way.cost < now[worst].cost {
                    now[worst] = way;
                }
            }
        }
        for way in &mut now[..many] {
            let from = self.ways[..self.many].iter();
            let from = from.map(|w| w.cost + JUMP * (w.lag / way.lag).log2().abs());
            way.cost += from.fold(self.none + CHANGE, f32::min);
        }
        let before = self.ways[..self.many].iter().map(|w| w.cost + CHANGE);
        let none = HOARSE + before.fold(self.none, f32::min);
        let best = (0..many).min_by(|a, b| now[*a].cost.total_cmp(&now[*b].cost));
        let least = best.map_or(none, |k| now[k].cost.min(none));
        now[..many].iter_mut().for_each(|w| w.cost -= least);
        (self.ways, self.many, self.none) = (now, many, none - least);
        self.voiced = self.none > 0.0;
        best.filter(|_| self.voiced).map(|k| now[k])
    }

    /// The period at sample `at`, near `lag`, at the full rate, and how well it
    /// fits. Nothing later than what may be looked at round `t` is.
    fn exactly(&self, at: i64, t: i64, lag: f64, wide: i64) -> (f64, f32) {
        let period = lag.round() as i64;
        let unit = self.look as i64 / 8;
        let want = (2 * period).clamp(3 * unit, 9 * unit);
        let after = t + self.look as i64 - self.late - at - (period + wide) / 2 - 2;
        // One so low that there is not enough after it is measured a little ago.
        let half = (want / 2).min(after.max(unit / 2).max(period / 2)) & !3;
        let at = at - (half - after).max(0);
        let n = (2 * half) as usize;
        // Every other sample of a fast one will do: there is nothing up there.
        let step = (self.skip / 4).max(1);
        let mut likes = [0.0f32; 2 * 17 + 1];
        let many = (2 * wide + 1) as usize;
        let from = at - half - period / 2;
        let a = self.tape.piece(from, n);
        let b = self.tape.piece(from + period - wide, n + many * step);
        // What is in the one stretch, and in the other as it moves along.
        let still = product(self.path, a, a, step);
        let mut moves = product(self.path, &b[..n], &b[..n], step);
        for (k, like) in likes[..many].iter_mut().enumerate() {
            let both = product(self.path, a, &b[k..k + n], step);
            *like = 2.0 * both / (still + moves).max(1e-12);
            let square = |x: f32| x * x;
            moves += (square(b[k + n]) - square(b[k])) / step as f32;
        }
        let top = (0..many)
            .max_by(|a, b| likes[*a].total_cmp(&likes[*b]))
            .unwrap_or(0);
        let found = (period - wide + top as i64) as f64;
        if top == 0 || top == many - 1 {
            return (found, likes[top]);
        }
        let (a, b, c) = (likes[top - 1], likes[top], likes[top + 1]);
        let bend = f64::from(a - 2.0 * b + c);
        let off = match bend < 0.0 {
            true => (0.5 * f64::from(a - c) / bend).clamp(-0.5, 0.5),
            false => 0.0,
        };
        (found + off, b)
    }
}

/// Two stretches multiplied together and added up, every `step`th sample.
fn product(path: Path, a: &[f32], b: &[f32], step: usize) -> f32 {
    if step != 1 {
        let mut sums = [0.0f32; 8];
        for (k, (a, b)) in a.iter().zip(b).step_by(step).enumerate() {
            sums[k & 7] += a * b;
        }
        return sums.iter().sum();
    }
    #[inline(always)]
    fn work<E: Eight>(a: &[f32], b: &[f32], out: &mut f32) {
        let mut sums = E::all(0.0);
        for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
            sums = sums + E::of(a) * E::of(b);
        }
        *out = sums.each().iter().sum();
    }
    let mut out = 0.0;
    let to = &mut out;
    on_path!(path, work(a: &[f32], b: &[f32], to: &mut f32));
    out
}
