//! **A finished recording taken apart** into a voice, drums, a bass and everything else.
//!
//! Nothing here was taught what an instrument sounds like. It goes by what is usual of a
//! mixed song:
//!
//! * A **voice** is in the middle, and it is what does not come round again: each moment is
//!   held against those of the song that are most like it, and what is louder than it usually
//!   is then is not part of what repeats. (Rafii and Pardo call that REPET-SIM.)
//! * **Drums** begin at once and are over soon, and are broad; what has a pitch goes on and is
//!   narrow. A median along time leaves the one and a median along frequency the other
//!   (Fitzgerald). A bass drum is as narrow as a bass, so that down there only time counts.
//! * The **bass** is what is left at the bottom.
//!
//! So each has something of the others in it, a song in one channel gives up its voice less
//! well, and a guitar that plays one solo in the middle is a voice. Together the four are the
//! recording, to the sample: what is not in the first three is the fourth.
//!
//! How well it does is held by `tests/unmix.rs`, against songs whose parts are known.

use crate::fft::Real;

/// What a recording is taken apart into, in the order they are given.
pub const PARTS: [&str; 4] = ["Voice", "Drums", "Bass", "Other"];

/// How many frames are worked on at once, and how many more on each side are looked at.
const CORE: usize = 512;
const AROUND: usize = 48;
/// The medians, in frames and in bins of the spectrum.
const LONG: usize = 31;
const BROAD: usize = 35;
/// How often what is broad and what goes on are told apart again from what was found.
const TIMES: usize = 3;
/// Under this, in Hz, what begins suddenly is a drum however narrow it is.
const LOW: f32 = 250.0;
/// A voice is over this, and a bass under this.
const VOICE: f32 = 110.0;
const BASS: f32 = 220.0;
/// How the sound of a moment is described, to find those like it: bands of the spectrum, of
/// this many moments around it, every second one.
const BANDS: usize = 32;
const CONTEXT: usize = 12;
/// How many of them are looked at, none nearer than this to another.
const ALIKE: usize = 21;
const APART: usize = 8;
/// Less like it than this is not like it at all.
const LIKE: f32 = 0.1;

/// Take `sides` apart, one channel or two of them at `rate`, with as many threads as
/// `workers`. `going` is told how far it is, from 0 to 1, and says whether to go on. `None` if
/// it said no.
pub fn unmix(
    sides: &[&[f32]],
    rate: f32,
    workers: usize,
    mut going: impl FnMut(f32) -> bool,
) -> Option<[Vec<Vec<f32>>; 4]> {
    let len = sides.iter().map(|s| s.len()).min().unwrap_or(0);
    let plan = Plan::new(rate);
    let frames = (len + plan.n) / plan.hop + 1;
    let workers = workers.max(1);
    let mut parts: [Vec<Vec<f32>>; 4] = std::array::from_fn(|_| vec![vec![0.0; len]; sides.len()]);
    if len == 0 || sides.is_empty() {
        return Some(parts);
    }

    // How loud every bin of every frame is, both sides together.
    let mut loud = vec![0.0f32; frames * plan.bins];
    let share = frames.div_ceil(workers);
    std::thread::scope(|on| {
        for (i, loud) in loud.chunks_mut(share * plan.bins).enumerate() {
            let plan = &plan;
            on.spawn(move || {
                let mut ear = Ear::new(plan);
                for (k, row) in loud.chunks_mut(plan.bins).enumerate() {
                    for side in sides {
                        ear.hear(plan, &side[..len], i * share + k);
                        row.iter_mut().zip(ear.re.iter().zip(&ear.im)).for_each(|(m, (re, im))| *m += re * re + im * im);
                    }
                    row.iter_mut().for_each(|m| *m = m.sqrt());
                }
            });
        }
    });
    let song = Song { looks: looks(&plan, &loud, frames), loud, frames };

    let cores: Vec<usize> = (0..frames).step_by(CORE).collect();
    for (wave, some) in cores.chunks(workers).enumerate() {
        if !going((wave * workers) as f32 / cores.len() as f32) {
            return None;
        }
        let made: Vec<_> = std::thread::scope(|on| {
            let (plan, song) = (&plan, &song);
            let begun: Vec<_> = some.iter().map(|at| on.spawn(move || piece(plan, song, sides, len, *at))).collect();
            begun.into_iter().map(|t| t.join()).collect()
        });
        for (at, made) in some.iter().zip(made) {
            // One that fell over did so over what it was given, and so would all the others.
            let made = made.ok()?;
            for (part, its) in parts.iter_mut().zip(made) {
                for (to, from) in part.iter_mut().zip(its) {
                    add(to, &from, (at * plan.hop) as isize - plan.n as isize);
                }
            }
        }
    }
    let [first @ .., rest] = &mut parts;
    for (c, rest) in rest.iter_mut().enumerate() {
        for (i, r) in rest.iter_mut().enumerate() {
            let heard = sides[c][i];
            // A broken sample is in none of them.
            *r = if heard.is_finite() { heard - first.iter().map(|p| p[c][i]).sum::<f32>() } else { 0.0 };
        }
    }
    Some(parts)
}

/// Add what begins at `at`, which can be before the beginning, to `to`.
fn add(to: &mut [f32], from: &[f32], at: isize) {
    let skip = (-at).max(0) as usize;
    let at = at.max(0) as usize;
    if skip < from.len() && at < to.len() {
        to[at..].iter_mut().zip(&from[skip..]).for_each(|(t, f)| *t += f);
    }
}

/// What does not change from one frame to the next.
struct Plan {
    n: usize,
    hop: usize,
    bins: usize,
    window: Vec<f32>,
    /// Of each bin: how much of it can be a voice, is low, and can be a bass.
    voice: Vec<f32>,
    low: Vec<f32>,
    bass: Vec<f32>,
    /// Where each band begins, and where the last ends.
    bands: Vec<usize>,
}

impl Plan {
    fn new(rate: f32) -> Self {
        // About a twelfth of a second at any rate.
        let n = if rate > 70_000.0 { 8192 } else if rate < 30_000.0 { 2048 } else { 4096 };
        let bins = n / 2 + 1;
        let hz = |k: usize| k as f32 * rate / n as f32;
        let under = |edge: f32, steep: i32| (0..bins).map(move |k| 1.0 / (1.0 + (hz(k) / edge).powi(steep)));
        let turn = std::f32::consts::TAU / n as f32;
        let bands = (0..=BANDS).map(|b| {
            let at = 60.0 * (12_000.0f32 / 60.0).powf(b as f32 / BANDS as f32);
            ((at * n as f32 / rate).ceil() as usize).min(bins)
        });
        Self {
            n,
            hop: n / 4,
            bins,
            window: (0..n).map(|i| (0.5 - 0.5 * (i as f32 * turn).cos()).sqrt()).collect(),
            voice: under(VOICE, 8).map(|u| 1.0 - u).collect(),
            low: under(LOW, 4).collect(),
            bass: under(BASS, 8).collect(),
            bands: bands.collect(),
        }
    }
}

/// One thread's transform, and what it heard last.
struct Ear {
    fft: Real,
    x: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Ear {
    fn new(plan: &Plan) -> Self {
        let none = |n| vec![0.0; n];
        Self { fft: Real::new(plan.n), x: none(plan.n), re: none(plan.bins), im: none(plan.bins) }
    }

    /// The frame `k` of `side`. The first is over just where the sound begins.
    fn hear(&mut self, plan: &Plan, side: &[f32], k: usize) {
        let begins = (k * plan.hop) as isize - plan.n as isize;
        for (i, (x, w)) in self.x.iter_mut().zip(&plan.window).enumerate() {
            let at = begins + i as isize;
            let s = if at >= 0 { side.get(at as usize).copied().unwrap_or(0.0) } else { 0.0 };
            *x = if s.is_finite() { s * w } else { 0.0 };
        }
        self.fft.forward(&self.x, &mut self.re, &mut self.im);
    }
}

/// What is known of all of it.
struct Song {
    loud: Vec<f32>,
    /// What each frame looks like, in [`BANDS`] numbers.
    looks: Vec<[f32; BANDS]>,
    frames: usize,
}

fn looks(plan: &Plan, loud: &[f32], frames: usize) -> Vec<[f32; BANDS]> {
    let mut all: Vec<[f32; BANDS]> = (loud.chunks(plan.bins))
        .map(|row| {
            std::array::from_fn(|b| {
                let band = &row[plan.bands[b]..plan.bands[b + 1].max(plan.bands[b])];
                band.iter().sum::<f32>() / band.len().max(1) as f32
            })
        })
        .collect();
    for b in 0..BANDS {
        let mut its: Vec<f32> = all.iter().map(|l| l[b]).collect();
        let usual = its.select_nth_unstable_by(frames / 2, f32::total_cmp).1.max(1e-7);
        all.iter_mut().for_each(|l| l[b] = (l[b] / usual * 3.0).ln_1p());
        let mean = all.iter().map(|l| l[b]).sum::<f32>() / frames as f32;
        all.iter_mut().for_each(|l| l[b] -= mean);
    }
    all
}

/// The frames from `at` on, as many as [`CORE`]: what each of the first three parts has in
/// them, from where the first of these frames begins. The fourth is empty.
fn piece(plan: &Plan, song: &Song, sides: &[&[f32]], len: usize, at: usize) -> [Vec<Vec<f32>>; 3] {
    let core = at..(at + CORE).min(song.frames);
    let (from, until) = (at.saturating_sub(AROUND), (core.end + AROUND).min(song.frames));
    let (rows, bins) = (until - from, plan.bins);
    let loud = &song.loud[from * bins..until * bins];

    // Each side as it is there, for how much of a bin is in the middle and to cut from.
    let mut ear = Ear::new(plan);
    let spectra: Vec<[Vec<f32>; 2]> = (sides.iter())
        .map(|side| {
            let (mut re, mut im) = (vec![0.0; rows * bins], vec![0.0; rows * bins]);
            for (k, (re, im)) in re.chunks_mut(bins).zip(im.chunks_mut(bins)).enumerate() {
                ear.hear(plan, &side[..len], from + k);
                re.copy_from_slice(&ear.re);
                im.copy_from_slice(&ear.im);
            }
            [re, im]
        })
        .collect();

    let mut voice = not_usual(plan, song, from, until);
    if let [l, r] = &spectra[..] {
        let both: Vec<f32> = (0..rows * bins).map(|i| l[0][i] * r[0][i] + l[1][i] * r[1][i]).collect();
        let all: Vec<f32> = loud.iter().map(|m| m * m).collect();
        let (both, all) = (blurred(&both, bins), blurred(&all, bins));
        for (v, (b, a)) in voice.iter_mut().zip(both.iter().zip(&all)) {
            *v *= (2.0 * b / (a + 1e-12)).clamp(0.0, 1.0).powi(4);
        }
    }
    for row in voice.chunks_mut(bins) {
        row.iter_mut().zip(&plan.voice).for_each(|(v, can)| *v *= can);
    }

    // What is left without it: what goes on, and what is broad.
    let left: Vec<f32> = loud.iter().zip(&voice).map(|(m, v)| m * (1.0 - v)).collect();
    let mut steady = along_time(&left, bins);
    let mut broad = along_frequency(&left, bins);
    // What stands out from before and after it. Found once: it is the same each time.
    let sudden: Vec<f32> = left.iter().zip(&steady).map(|(b, h)| (b - h).max(0.0)).collect();
    let mut drums = vec![0.0f32; rows * bins];
    for time in 0..TIMES {
        for i in 0..rows * bins {
            let low = plan.low[i % bins];
            let hit = broad[i] * broad[i] * (1.0 - low) + sudden[i] * sudden[i] * low;
            drums[i] = hit / (hit + steady[i] * steady[i] + 1e-12);
        }
        if time + 1 < TIMES {
            let of = |f: fn(f32) -> f32| left.iter().zip(&drums).map(|(b, d)| b * f(*d)).collect::<Vec<f32>>();
            broad = along_frequency(&of(|d| d), bins);
            steady = along_time(&of(|d| 1.0 - d), bins);
        }
    }

    // And back to sound.
    let long = (core.len() - 1) * plan.hop + plan.n;
    let scale = 0.5 / plan.n as f32;
    let (mut re, mut im) = (vec![0.0; bins], vec![0.0; bins]);
    std::array::from_fn(|part| {
        let share = |i: usize| match part {
            0 => voice[i],
            1 => (1.0 - voice[i]) * drums[i],
            _ => (1.0 - voice[i]) * (1.0 - drums[i]) * plan.bass[i % bins],
        };
        let side = |spectrum: &[Vec<f32>; 2]| {
            let mut out = vec![0.0; long];
            for k in core.clone() {
                let row = (k - from) * bins;
                for b in 0..bins {
                    let s = share(row + b) * scale;
                    (re[b], im[b]) = (spectrum[0][row + b] * s, spectrum[1][row + b] * s);
                }
                ear.fft.back(&re, &im, &mut ear.x);
                let begins = (k - at) * plan.hop;
                let to = &mut out[begins..begins + plan.n];
                to.iter_mut().zip(ear.x.iter().zip(&plan.window)).for_each(|(o, (x, w))| *o += x * w);
            }
            out
        };
        spectra.iter().map(side).collect()
    })
}

/// How much of each bin of these frames is more than it usually is when the song sounds like
/// that, from 0 to 1.
fn not_usual(plan: &Plan, song: &Song, from: usize, until: usize) -> Vec<f32> {
    let (frames, bins) = (song.frames, plan.bins);
    let first = from.saturating_sub(CONTEXT);
    let last = (until + CONTEXT).min(frames);
    // Each of these frames held against every one of the song, by itself.
    let alone: Vec<f32> = (first..last)
        .flat_map(|t| song.looks.iter().map(move |u| dot(&song.looks[t], u)))
        .collect();
    let size: Vec<f32> = song.looks.iter().map(|l| dot(l, l)).collect();
    let around = || (0..=2 * CONTEXT).step_by(2);
    let whole = |t: usize| -> f32 {
        let there = around().filter_map(|s| (t + s).checked_sub(CONTEXT).and_then(|t| size.get(t)));
        there.sum::<f32>().sqrt() + 1e-9
    };
    let wholes: Vec<f32> = (0..frames).map(whole).collect();

    let mut out = vec![0.0; (until - from) * bins];
    let mut like = vec![0.0f32; frames];
    for (t, out) in (from..until).zip(out.chunks_mut(bins)) {
        // With what is around both of them.
        like.fill(0.0);
        for s in around() {
            let Some(row) = (t + s).checked_sub(CONTEXT).filter(|r| *r < last) else {
                continue;
            };
            let row = &alone[(row - first) * frames..][..frames];
            // like[u] += row[u + s - CONTEXT]
            match s.checked_sub(CONTEXT) {
                Some(ahead) => like.iter_mut().zip(&row[ahead.min(frames)..]).for_each(|(l, r)| *l += r),
                None => {
                    let behind = (CONTEXT - s).min(frames);
                    like[behind..].iter_mut().zip(row).for_each(|(l, r)| *l += r);
                }
            }
        }
        like.iter_mut().zip(&wholes).for_each(|(l, w)| *l /= w * wholes[t]);
        let mut those = Vec::with_capacity(ALIKE);
        while those.len() < ALIKE {
            let best = like.iter().enumerate().fold((0, -2.0), |a, (i, l)| if *l > a.1 { (i, *l) } else { a });
            if best.1 <= -2.0 || (best.1 < LIKE && those.len() > 4) {
                break;
            }
            those.push(&song.loud[best.0 * bins..][..bins]);
            like[best.0.saturating_sub(APART)..(best.0 + APART + 1).min(frames)].fill(-2.0);
        }
        let now = &song.loud[t * bins..][..bins];
        let mut seen = [0.0f32; ALIKE];
        for (b, (out, now)) in out.iter_mut().zip(now).enumerate() {
            let seen = &mut seen[..those.len()];
            seen.iter_mut().zip(&those).for_each(|(s, row)| *s = row[b]);
            let usual = seen.select_nth_unstable_by(those.len() / 2, f32::total_cmp).1.min(*now);
            let more = now - usual;
            *out = more * more / (more * more + usual * usual + 1e-12);
        }
    }
    out
}

fn dot(a: &[f32; BANDS], b: &[f32; BANDS]) -> f32 {
    // Eight at a time, which a processor does at once.
    let mut sums = [0.0f32; 8];
    for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        sums.iter_mut().zip(a.iter().zip(b)).for_each(|(s, (a, b))| *s += a * b);
    }
    sums.iter().sum()
}

/// Each bin with the eight around it.
fn blurred(x: &[f32], bins: usize) -> Vec<f32> {
    let rows = x.len() / bins;
    let mut out = vec![0.0; x.len()];
    for (k, out) in out.chunks_mut(bins).enumerate() {
        for row in k.saturating_sub(1)..(k + 2).min(rows) {
            let row = &x[row * bins..][..bins];
            for (b, o) in out.iter_mut().enumerate() {
                *o += row[b.saturating_sub(1)..(b + 2).min(bins)].iter().sum::<f32>();
            }
        }
    }
    out
}

fn along_frequency(x: &[f32], bins: usize) -> Vec<f32> {
    let mut out = vec![0.0; x.len()];
    let mut held = Vec::with_capacity(BROAD);
    x.chunks(bins).zip(out.chunks_mut(bins)).for_each(|(x, out)| medians(x, out, BROAD, &mut held));
    out
}

fn along_time(x: &[f32], bins: usize) -> Vec<f32> {
    let rows = x.len() / bins;
    let mut out = vec![0.0; x.len()];
    let (mut line, mut found) = (vec![0.0; rows], vec![0.0; rows]);
    let mut held = Vec::with_capacity(LONG);
    for b in 0..bins {
        line.iter_mut().enumerate().for_each(|(k, l)| *l = x[k * bins + b]);
        medians(&line, &mut found, LONG, &mut held);
        found.iter().enumerate().for_each(|(k, f)| out[k * bins + b] = *f);
    }
    out
}

/// The middle one of the `wide` around each, or of as many as there are at the ends. `held` is
/// room for them.
fn medians(x: &[f32], out: &mut [f32], wide: usize, held: &mut Vec<f32>) {
    let half = wide / 2;
    held.clear();
    let put = |held: &mut Vec<f32>, v: f32| {
        let at = held.partition_point(|h| *h < v);
        held.insert(at, v);
    };
    x.iter().take(half).for_each(|v| put(held, *v));
    for (i, out) in out.iter_mut().enumerate() {
        if let Some(v) = x.get(i + half) {
            put(held, *v);
        }
        if let Some(gone) = i.checked_sub(half + 1) {
            let at = held.partition_point(|h| *h < x[gone]);
            held.remove(at);
        }
        *out = held[held.len() / 2];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_one_of_those_around_each() {
        let x = [5.0, 1.0, 4.0, 2.0, 3.0];
        let mut out = [0.0; 5];
        medians(&x, &mut out, 3, &mut Vec::new());
        assert_eq!(out, [5.0, 4.0, 2.0, 3.0, 3.0]);
    }

    #[test]
    fn nothing_and_hardly_anything_come_back_as_they_were() {
        let on = |_| true;
        assert!(unmix(&[&[], &[]], 48_000.0, 2, on).unwrap().iter().flatten().all(Vec::is_empty));
        let click = [0.0, 1.0, f32::NAN, 0.5];
        let parts = unmix(&[&click], 48_000.0, 2, on).unwrap();
        for i in [0, 1, 3] {
            assert!((parts.iter().map(|p| p[0][i]).sum::<f32>() - click[i]).abs() < 1e-6);
        }
        assert!(parts.iter().flatten().flatten().all(|s| s.is_finite()));
        assert!(unmix(&[&click], 48_000.0, 2, |_| false).is_none());
    }
}
