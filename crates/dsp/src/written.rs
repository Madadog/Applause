//! **A recording written down as notes**: the melody of one voice or instrument.
//!
//! What is heard of it every few milliseconds is its pitch and how loud it is
//! ([`follow`](crate::follow)). A sung note is never at its pitch for long: it is slid
//! into, it shakes, and it sinks at the end. So which note it is, is not asked of every
//! moment but of all of them together: the line of notes and rests is looked for that
//! is nearest to the pitch all the way with the fewest changes (Viterbi). The voice may
//! be a bit sharp or flat as a whole, which is found first and taken off.
//!
//! A note that is played twice has one pitch, so it is cut where it is struck again.

use crate::effects::common::{biquad_coeffs, Biquad, FilterMode};
use crate::follow::{Follower, Traces, SILENCE};
use crate::sampler::onsets::onsets;

/// One note of a melody.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sung {
    /// From when to when, in seconds.
    pub from: f64,
    pub to: f64,
    /// As MIDI counts, in tune.
    pub key: u8,
    /// How loud it is at its loudest, in dB under the loudest of all.
    pub level: f32,
}

/// A melody, and how many semitones it was sharp (or flat, below nothing).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Melody {
    pub notes: Vec<Sung>,
    pub sharp: f32,
}

/// Readings that go together: pitch is looked at half as often.
const EVERY: usize = 2;
/// Half of how long a voice takes to shake once, in moments of ten milliseconds.
const SHAKE: usize = 9;
/// A key that lasts for less than this many moments may be one that is slid through.
const PASSING: usize = 11;
/// This far under the loudest, in dB, nothing is part of the melody.
const UNDER: f32 = 45.0;
/// What it costs to go on to another note, in moments that are half a semitone off.
const CHANGE: f32 = 7.0;
/// Shorter than this, in seconds, it is no note.
const SHORTEST: f64 = 0.06;
/// A slide from one note to the next takes less than this, in seconds.
const QUICK: f64 = 0.13;
/// So far under its loudest, in dB, a note is over.
const DYING: f32 = 30.0;
/// How much louder it gets where a note is struck again, in dB.
const AGAIN: f32 = 4.0;

/// The melody of `l` and `r`. Empty if nothing in it has a pitch.
pub fn melody(l: &[f32], r: &[f32], rate: f32) -> Melody {
    if !(rate.is_finite() && rate > 4_000.0) {
        return Melody::default();
    }
    let mut ear = Follower::new(rate);
    for (l, r) in l.chunks(512).zip(r.chunks(512)) {
        ear.push(l, r);
    }
    let heard = ear.finish();
    let mono: Vec<f32> = l.iter().zip(r).map(|(l, r)| 0.5 * (l + r)).collect();
    let pitch = pitches(&heard, &mono, rate);
    let Some(sharp) = detuned(&pitch) else {
        return Melody::default();
    };
    let mut keys = line(&pitch, sharp);
    leave_slides(&mut keys, &pitch);
    let struck = onsets(&mono, rate);
    let struck: Vec<f64> = struck.iter().map(|o| o.at as f64 / f64::from(rate)).collect();
    let mut notes = cut(&keys, &heard, &struck);
    let most = notes.iter().map(|n| n.level).fold(SILENCE, f32::max);
    notes.iter_mut().for_each(|n| n.level -= most);
    Melody { notes, sharp }
}

/// The pitch at every other reading, as MIDI counts, or nothing where there is none or
/// it is too soft.
fn pitches(heard: &Traces, x: &[f32], rate: f32) -> Vec<Option<f32>> {
    let loud = &heard.loud[0];
    let least = loud.iter().copied().fold(SILENCE, f32::max) - UNDER;
    (0..heard.len() / EVERY)
        .map(|k| {
            let k = k * EVERY;
            let hz = heard.pitch[k];
            (hz > 0.0 && loud[k] > least).then(|| {
                let at = ((k as f64 + 0.5) * heard.hop * f64::from(rate)) as usize;
                let hz = an_octave_up(x, at, hz, rate);
                69.0 + 12.0 * (hz / 440.0).log2()
            })
        })
        .collect()
}

/// The pitch `hz` round sample `at`, or that an octave or two over it: what comes back
/// after one round comes back after two as well, and after a low note the ear goes on
/// hearing a high one that way. It is the higher one if of all its partials only every
/// other one is there.
fn an_octave_up(x: &[f32], at: usize, mut hz: f32, rate: f32) -> f32 {
    for _ in 0..2 {
        // Long enough to tell one partial from the next.
        let long = ((4.5 / hz * rate) as usize).clamp(256, 8_192);
        let from = at.saturating_sub(long / 2);
        let part = &x[from.min(x.len())..(from + long).min(x.len())];
        let level = |n: usize| -> f32 {
            let turn = std::f32::consts::TAU / rate * hz * n as f32;
            if turn > 2.5 || part.len() < long / 2 {
                return 0.0;
            }
            // So much of one sine, through a window.
            let by = 2.0 * turn.cos();
            let round = std::f32::consts::TAU / part.len() as f32;
            let (mut a, mut b) = (0.0f32, 0.0f32);
            for (k, x) in part.iter().enumerate() {
                let now = x * (0.5 - 0.5 * (round * (k as f32 + 0.5)).cos()) + by * a - b;
                (a, b) = (now, a);
            }
            (a * a + b * b - by * a * b).max(0.0)
        };
        let odd: f32 = [1, 3, 5, 7].into_iter().map(level).sum();
        let even: f32 = [2, 4, 6, 8].into_iter().map(level).sum();
        if odd > 0.02 * even || even == 0.0 {
            break;
        }
        hz *= 2.0;
    }
    hz
}

/// How far from the keys it all is, from half a semitone under to half of one over.
fn detuned(pitch: &[Option<f32>]) -> Option<f32> {
    let turn = std::f32::consts::TAU;
    // A voice that shakes is at either end of it for longest, and its note is the middle.
    // So each is the mean of one shake round it, where the pitch goes on for so long; and
    // where that holds still it is on its note, more than where it moves.
    let middle: Vec<Option<f32>> = (0..pitch.len())
        .map(|k| {
            let near = pitch.get(k.checked_sub(SHAKE)?..k + SHAKE + 1)?;
            near.iter().copied().sum::<Option<f32>>().map(|all| all / near.len() as f32)
        })
        .collect();
    let still = middle.windows(3).filter_map(|w| match w {
        [Some(a), Some(b), Some(c)] => Some((*b, 1.0 / (0.05 + (a - b).abs().max((c - b).abs())))),
        _ => None,
    });
    let (x, y, n) = still.fold((0.0, 0.0, 0), |(x, y, n), (p, by)| {
        (x + by * (turn * p).cos(), y + by * (turn * p).sin(), n + 1)
    });
    (n > 0).then(|| y.atan2(x) / turn)
}

/// Which key it is at each moment.
fn line(pitch: &[Option<f32>], sharp: f32) -> Vec<Option<u8>> {
    let there = || pitch.iter().flatten().map(|p| p - sharp);
    let lo = there().fold(127.0f32, f32::min).round().clamp(0.0, 127.0) as usize;
    let hi = there().fold(0.0f32, f32::max).round().clamp(0.0, 127.0) as usize;
    if lo > hi {
        return vec![None; pitch.len()];
    }
    // The first is a rest.
    let many = hi - lo + 2;
    let costs = |p: Option<f32>, n: usize| match (p, n) {
        (None, 0) => 0.0,
        (Some(_), 0) => 1.2,
        // A consonant in the middle of a note.
        (None, _) => 0.7,
        (Some(p), n) => {
            let off = 2.0 * (p - sharp - (lo + n - 1) as f32).abs();
            (off * off).min(5.0)
        }
    };
    let mut so_far: Vec<f32> = (0..many).map(|n| if n == 0 { 0.0 } else { CHANGE }).collect();
    let mut from: Vec<u8> = Vec::with_capacity(pitch.len() * many);
    for p in pitch {
        let (best, least) = so_far
            .iter()
            .enumerate()
            .fold((0, f32::MAX), |b, (n, c)| if *c < b.1 { (n, *c) } else { b });
        for (n, c) in so_far.iter_mut().enumerate() {
            // To a rest it is half as far: notes end.
            let change = least + if n == 0 { 0.5 * CHANGE } else { CHANGE };
            let goes_on = *c <= change;
            from.push(if goes_on { n } else { best } as u8);
            *c = c.min(change) + costs(*p, n);
        }
        // What counts is how far apart they are.
        so_far.iter_mut().for_each(|c| *c -= least);
    }
    let mut at = (0..many).min_by(|a, b| so_far[*a].total_cmp(&so_far[*b])).unwrap_or(0);
    let mut out = vec![None; pitch.len()];
    for (k, out) in out.iter_mut().enumerate().rev() {
        *out = (at > 0).then(|| (lo + at - 1) as u8);
        at = usize::from(from[k * many + at]);
    }
    out
}

/// A key that is only slid through, from one under it to one over it or the other way,
/// belongs to where the slide goes.
fn leave_slides(keys: &mut [Option<u8>], pitch: &[Option<f32>]) {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut k = 0;
    while k < keys.len() {
        let long = keys[k..].iter().take_while(|n| **n == keys[k]).count();
        runs.push((k, k + long));
        k += long;
    }
    if let Some(first) = runs.first().filter(|_| runs.len() > 1) {
        slide_up_to(keys, pitch, *first);
    }
    for w in (1..runs.len().saturating_sub(1)).rev() {
        let (from, to) = runs[w];
        slide_up_to(keys, pitch, (from, to));
        let (Some(a), Some(b), Some(c)) = (keys[from - 1], keys[from], keys[to]) else {
            continue;
        };
        let between = (a < b && b < c) || (a > b && b > c);
        let ends = pitch[from..to].iter().flatten();
        let (lo, hi) = ends.fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        if between && to - from < PASSING && hi - lo > 0.5 {
            keys[from..to].fill(Some(c));
        }
    }
}

/// Where nothing was found from one moment to another, but there is a pitch that leads
/// into the note after it: that is where the note begins.
fn slide_up_to(keys: &mut [Option<u8>], pitch: &[Option<f32>], (from, to): (usize, usize)) {
    if keys[from].is_some() {
        return;
    }
    let long = pitch[from..to].iter().rev().take_while(|p| p.is_some()).count();
    if long < 2 * PASSING {
        let key = keys[to];
        keys[to - long..to].fill(key);
    }
}

/// The notes of the line, cut where they are struck again and each from where it is
/// struck.
fn cut(keys: &[Option<u8>], heard: &Traces, struck: &[f64]) -> Vec<Sung> {
    let heard_every = heard.hop;
    let each = heard_every * EVERY as f64;
    let loud = &heard.loud[0];
    let at = |seconds: f64| ((seconds / heard.hop) as usize).min(loud.len());
    // The loudest and the softest of a while.
    let most = |from: f64, to: f64| {
        let part = &loud[at(from.max(0.0))..at(to)];
        part.iter().copied().fold(SILENCE, f32::max)
    };
    let least = |from: f64, to: f64| {
        let part = &loud[at(from.max(0.0))..at(to)];
        part.iter().copied().fold(0.0, f32::min)
    };
    let mut out: Vec<Sung> = Vec::new();
    let mut k = 0;
    while k < keys.len() {
        let long = keys[k..].iter().take_while(|n| **n == keys[k]).count();
        let (from, to) = (k as f64 * each, (k + long) as f64 * each);
        k += long;
        let Some(key) = keys[k - 1] else {
            continue;
        };
        let mut cuts = vec![from];
        for s in struck.iter().filter(|s| **s > from + SHORTEST && **s < to - SHORTEST) {
            let rise = most(*s, s + 0.05) - least(s - 0.05, *s + 0.01);
            if rise > AGAIN && s - cuts[cuts.len() - 1] > SHORTEST {
                cuts.push(*s);
            }
        }
        cuts.push(to);
        for (n, w) in cuts.windows(2).enumerate() {
            // A pitch is known only once it has gone round a few times, which takes a low
            // voice longer: until then it is a sound about as loud.
            let hz = 440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0);
            let blind = ((0.03 + 3.5 / hz) / heard.hop) as usize;
            let level = most(w[0], w[1]);
            let back = (at(w[0]).saturating_sub(blind)..at(w[0])).rev();
            let back = back.take_while(|k| loud[*k] > level - 12.0).count();
            let there = w[0] - back as f64 * heard.hop;
            let near = |s: &&f64| (**s - there).abs() < 0.05;
            let first = struck.iter().filter(near).min_by(|a, b| {
                (*a - there).abs().total_cmp(&(*b - there).abs())
            });
            // Too quick a slide has no pitch, but the voice goes on all through it.
            let slid = || {
                let to = out.last().map(|n| n.to)?;
                let gap = w[0] - to;
                let on = gap < QUICK && least(to, w[0]) > most(w[0], w[1]) - 20.0;
                on.then_some(to)
            };
            let begins = match n {
                0 => first.copied().or_else(slid).unwrap_or(there),
                _ => w[0],
            };
            if w[1] - begins < SHORTEST {
                continue;
            }
            // One begins where the other stops.
            if let Some(last) = out.last_mut() {
                last.to = last.to.min(begins);
            }
            // What dies away after a note is let go is no part of it.
            let heard = (at(begins)..at(w[1])).rev().find(|k| loud[*k] > level - DYING);
            let to = heard.map_or(w[1], |k| (k + 1) as f64 * heard_every);
            out.push(Sung { from: begins, to, key, level });
        }
    }
    out.retain(|n| n.to - n.from >= 0.5 * SHORTEST);
    out
}

/// The drums that are told apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Drum {
    Kick,
    Snare,
    /// A closed hat, or what sounds like one: a shaker, a ride played short.
    Hat,
    /// An open hat or a cymbal.
    Open,
}

impl Drum {
    /// Its key as General MIDI has it.
    pub fn key(self) -> u8 {
        match self {
            Self::Kick => 36,
            Self::Snare => 38,
            Self::Hat => 42,
            Self::Open => 46,
        }
    }
}

/// One drum struck.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// When, in seconds.
    pub at: f64,
    pub drum: Drum,
    /// How loud, in dB under the loudest of its kind.
    pub level: f32,
}

/// The parts of the spectrum a drum is known by, in Hz: a bass drum's, the skin of a
/// snare drum, its wires, and metal.
const PARTS: [[f32; 2]; 4] = [[30.0, 110.0], [160.0, 420.0], [1_200.0, 4_500.0], [7_500.0, 15_000.0]];
/// How far apart closed hats and open ones are, in dB, a tenth of a second on.
const APART: f32 = 8.0;
/// And less than this is left of none that is open.
const CLOSED: f32 = -28.0;
/// How long a hit is listened to, in seconds.
const STRUCK: f64 = 0.045;

/// What is struck in `l` and `r`, in order. Two drums at once are two hits.
pub fn drums(l: &[f32], r: &[f32], rate: f32) -> Vec<Hit> {
    let mono: Vec<f32> = l.iter().zip(r).map(|(l, r)| 0.5 * (l + r)).collect();
    let found = |x: &[f32], sure: f32| -> Vec<usize> {
        let all = onsets(x, rate);
        all.iter().filter(|o| o.sure > sure).map(|o| o.at as usize).collect()
    };
    let bands = PARTS.map(|[from, to]| band(&mono, from, to, rate));
    // A soft hat right after a bass drum is hardly anything of the whole.
    let mut struck = found(&mono, 0.03);
    let near = (0.025 * rate) as usize;
    for at in found(&bands[3], 0.03) {
        if struck.iter().all(|s| s.abs_diff(at) > near) {
            struck.push(at);
        }
    }
    struck.sort_unstable();
    let long = (STRUCK * f64::from(rate)) as usize;
    let parts = bands.map(|band| power(&band));
    let mean = |part: usize, from: usize, to: usize| -> f32 {
        let (from, to) = (from.min(mono.len()), to.min(mono.len()));
        ((parts[part][to] - parts[part][from]) / (to - from).max(1) as f64).max(0.0) as f32
    };
    // How much louder each part is for the hit.
    let rises: Vec<[f32; 4]> = struck
        .iter()
        .map(|at| {
            std::array::from_fn(|p| {
                let before = mean(p, at.saturating_sub(long / 3), *at);
                (mean(p, *at, at + long) - before).max(0.0)
            })
        })
        .collect();
    // The loudest of some of them, but for the odd one out.
    let most = |part: usize, of: &[bool]| -> f32 {
        let some = rises.iter().zip(of).filter(|(_, of)| **of);
        let mut all: Vec<f32> = some.map(|(r, _)| r[part]).collect();
        all.sort_by(f32::total_cmp);
        all.get(all.len() * 19 / 20).copied().unwrap_or(0.0)
    };
    let any = vec![true; rises.len()];
    let (low_most, wires_most) = (most(0, &any), most(2, &any));
    let kicks: Vec<bool> = (rises.iter())
        .map(|[low, _, wires, _]| *low > 0.02 * low_most && low > wires)
        .collect();
    // What sounds like a snare drum, by itself: wires and a skin under them, or as good as
    // no metal.
    let like = |[_, skin, wires, metal]: &[f32; 4]| {
        *wires > 0.5 * metal && (*skin > 0.03 * wires || *wires > 4.0 * metal)
    };
    let alone: Vec<bool> = (rises.iter().zip(&kicks))
        .map(|(r, kick)| !kick && r[2] > 0.01 * wires_most && like(r))
        .collect();
    let snare_most = most(2, &alone);
    // The click of a bass drum is not wires, unless there is as much of it.
    let snares: Vec<bool> = (rises.iter().zip(&kicks).zip(&alone))
        .map(|((r, kick), alone)| {
            let enough = 0.3 * snare_most + 0.02 * r[0];
            *alone || (*kick && r[2] > enough && r[2] > 0.5 * r[3])
        })
        .collect();
    let bare: Vec<bool> = kicks.iter().zip(&snares).map(|(a, b)| !a && !b).collect();
    let hat_most = most(3, &bare);

    let mut out: Vec<Hit> = Vec::new();
    // How much of each hat is left a while later, where nothing comes between.
    let mut left: Vec<(usize, f32)> = Vec::new();
    for (k, (at, rise)) in struck.iter().zip(&rises).enumerate() {
        let [low, _, wires, metal] = *rise;
        let mut hit = |drum: Drum, power: f32| {
            let (at, level) = (*at as f64 / f64::from(rate), 10.0 * power.max(1e-12).log10());
            out.push(Hit { at, drum, level });
        };
        if kicks[k] {
            hit(Drum::Kick, low);
        }
        if snares[k] {
            // What of the metal is under a snare drum nobody can tell.
            hit(Drum::Snare, wires);
            continue;
        }
        let heard = match kicks[k] {
            true => metal > 0.15 * hat_most && metal > 0.3 * wires,
            false => metal > 0.005 * hat_most,
        };
        if heard {
            hit(Drum::Hat, metal);
            let later = at + 3 * long;
            if !kicks[k] && struck.get(k + 1).is_none_or(|next| *next > later) {
                let after = mean(3, later - long, later).max(1e-12);
                left.push((out.len() - 1, 10.0 * (after / metal).log10()));
            }
        }
    }
    // How long a hat goes on is another thing in every kit, so the open ones are known by
    // the closed ones: where there are both, they are some way apart.
    left.sort_by(|a, b| a.1.total_cmp(&b.1));
    let gap = left.windows(2).map(|w| w[1].1 - w[0].1).enumerate();
    if let Some((k, _)) = gap.max_by(|a, b| a.1.total_cmp(&b.1)).filter(|g| g.1 > APART) {
        let open = left[k + 1..].iter().filter(|l| l.1 > CLOSED);
        open.for_each(|(n, _)| out[*n].drum = Drum::Open);
    }
    for drum in [Drum::Kick, Drum::Snare, Drum::Hat, Drum::Open] {
        let mut same: Vec<&mut Hit> = out.iter_mut().filter(|h| h.drum == drum).collect();
        let most = same.iter().map(|h| h.level).fold(SILENCE, f32::max);
        same.iter_mut().for_each(|h| h.level -= most);
    }
    out
}

/// What there is of `x` between two frequencies.
fn band(x: &[f32], from: f32, to: f32, rate: f32) -> Vec<f32> {
    let mut cuts = [Biquad::default(); 4];
    let half = std::f32::consts::FRAC_1_SQRT_2;
    for (k, cut) in cuts.iter_mut().enumerate() {
        let (mode, hz) = match k < 2 {
            true => (FilterMode::HighPass, from),
            false => (FilterMode::LowPass, to),
        };
        cut.set(biquad_coeffs(mode, rate, hz.min(0.45 * rate), half, 0.0));
    }
    let (mut l, mut r) = (x.to_vec(), vec![0.0; x.len()]);
    Biquad::chain(&mut cuts, &mut l, &mut r);
    l
}

/// The sum of the squares of `x` up to each sample.
fn power(x: &[f32]) -> Vec<f64> {
    let mut sum = 0.0;
    std::iter::once(0.0)
        .chain(x.iter().map(|x| {
            sum += f64::from(*x) * f64::from(*x);
            sum
        }))
        .collect()
}
