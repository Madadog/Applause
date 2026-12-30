//! **How the places are made**, each out of what makes it what it is.
//!
//! A room is made of what is known about rooms. The first echoes are found by
//! mirroring the source in the walls (Allen and Berkley's images), and where
//! those get too many to tell apart they give way to noise of the power that so
//! many images would have: 4πc/V for every second, whatever the room. Then all
//! of it dies away, each band in the time the room is said to have. Nothing
//! else is needed for the early part to join the late one at the right level,
//! or for a large room to be further off than a small one.
//!
//! What is not a room is made likewise out of what makes it what it is: a plate
//! in which the low notes travel slowest, a spring that bends every echo, tree
//! trunks. And some are only shapes.

use std::f32::consts::PI;

use super::super::common::ease;
use super::alike;
use super::fourier::{Fourier, Lanes};
use super::shape::{between, weigh, Dice, Times, CENTRES};
use super::spaces::{times, LONGEST, RATE};

/// Metres a second.
const SOUND: f32 = 343.0;

pub(super) struct Room {
    /// Metres: across, from front to back, and up.
    pub size: [f32; 3],
    pub times: Times,
    /// Where the sound is, left and right of the middle by so much, and from
    /// the front wall and the floor.
    pub from: [f32; 3],
    /// Where it is heard, the same way.
    pub ears: [f32; 3],
    /// How uneven the walls are: how much of what they send back is scattered.
    pub rough: f32,
    /// Whether there is no ceiling.
    pub open: bool,
}

pub(super) fn samples(seconds: f32) -> usize {
    (seconds.min(LONGEST) * RATE) as usize
}

/// How much of a decay is kept: enough to make it twice as long.
fn long_enough(times: &Times) -> usize {
    samples(2.2 * times[1..7].iter().copied().fold(0.0, f32::max))
}

pub(super) fn die_away(sides: &mut [Vec<f32>], times: &Times) {
    let mut each = Vec::new();
    weigh(sides, RATE, |t, bin, gains| {
        if each.is_empty() {
            each.extend((0..gains.len()).map(|k| 6.907_755 / between(times, k as f32 * bin)));
        }
        for (g, by) in gains.iter_mut().zip(&each) {
            *g = alike::exp(-by * t);
        }
    });
}

/// Four of noise. What one source sends to the two ears is the same under
/// `under` Hz, as it is where they are nearer to one another than a wave is
/// long.
pub(super) fn noise(n: usize, under: f32, dice: &mut Dice) -> Vec<Vec<f32>> {
    let pole = 1.0 - alike::exp(-2.0 * PI * under / RATE);
    let mut out = Vec::new();
    for _ in 0..2 {
        let mut pair = [Vec::with_capacity(n), Vec::with_capacity(n)];
        let (mut both, mut own) = (0.0f32, [0.0f32; 2]);
        for _ in 0..n {
            both += (dice.noise() - both) * pole;
            for (side, low) in pair.iter_mut().zip(&mut own) {
                let x = dice.noise();
                *low += (x - *low) * pole;
                side.push(both + x - *low);
            }
        }
        out.extend(pair);
    }
    out
}

/// Put a click of `level` at `at` samples, which need not be a whole number.
fn click(side: &mut [f32], at: f32, level: f32) {
    let whole = at.floor();
    let f = at - whole;
    for j in -7i32..=8 {
        let t = j as f32 - f;
        let k = whole as i64 + i64::from(j);
        let Some(x) = usize::try_from(k).ok().and_then(|k| side.get_mut(k)) else {
            continue;
        };
        let sinc = if t.abs() < 1e-5 {
            1.0
        } else {
            alike::sin(PI * t) / (PI * t)
        };
        let w = alike::cos(0.5 * PI * t / 8.5);
        *x += level * sinc * w * w;
    }
}

pub(super) fn make_room(room: &Room, dice: &mut Dice) -> Vec<Vec<f32>> {
    let n = long_enough(&room.times);
    let [wide, deep, high] = room.size;
    let volume = wide * deep * high;
    let middle = 0.5 * wide;
    let of = |p: [f32; 3], side: f32| [middle + side * p[0], p[1], p[2]];
    // Never quite in the middle: nobody stands there, and it rings if they do.
    let from = [-1.0, 1.0].map(|s| of(room.from, s * 1.07 + 0.05));
    let ears = [-1.0, 1.0].map(|s| of(room.ears, s * 0.96 - 0.03));
    let apart = |a: [f32; 3], b: [f32; 3]| {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    };
    let nearest = from
        .iter()
        .flat_map(|a| ears.map(|b| apart(*a, b)))
        .fold(f32::MAX, f32::min);
    // Until when the echoes are counted one by one.
    let mixed = (0.001_5 * volume.sqrt()).clamp(0.018, 0.16);
    let (t0, t1) = (0.4 * mixed, 1.6 * mixed);
    let counted = |t: f32| 1.0 - ease(((t - t0) / (t1 - t0)).clamp(0.0, 1.0));
    let mut sides = vec![vec![0.0f32; n]; 4];
    let far = (t1 * SOUND + nearest).max(if room.open { 260.0 } else { 0.0 });
    let turns = |d: f32| (0.5 * far / d) as i32 + 1;
    let (nx, ny, nz) = (turns(wide), turns(deep), turns(high));
    for x in -nx..=nx {
        for y in -ny..=ny {
            for z in -nz..=nz {
                for flip in 0..8 {
                    let turned = [flip & 1, flip >> 1 & 1, flip >> 2 & 1];
                    let bounces = (x - turned[0]).abs() + x.abs() + (y - turned[1]).abs() + y.abs();
                    let up = (z - turned[2]).abs() + z.abs();
                    // The sound itself is what the reverb is added to.
                    if bounces + up == 0 || room.open && (z != 0) {
                        continue;
                    }
                    let mirrored = |p: [f32; 3]| {
                        let at = |k: usize, n: i32| {
                            let p = if turned[k] == 1 { -p[k] } else { p[k] };
                            p + 2.0 * n as f32 * room.size[k]
                        };
                        [at(0, x), at(1, y), at(2, z)]
                    };
                    // A wall is not a mirror, nor a room a box.
                    let off = 0.25 * room.rough * ((bounces + up) as f32).sqrt();
                    let moved = [dice.either(), dice.either(), dice.either()].map(|r| off * r);
                    let level = 1.0 + 0.3 * dice.either();
                    for (s, from) in from.iter().enumerate() {
                        let image = mirrored(*from);
                        let image = std::array::from_fn(|k| image[k] + moved[k]);
                        for (e, ear) in ears.iter().enumerate() {
                            let d = apart(image, *ear).max(0.3);
                            let t = (d - nearest) / SOUND;
                            let there = if room.open { 1.0 } else { counted(t) };
                            if there <= 0.0 || t < 0.0 {
                                continue;
                            }
                            let level = level * there * heard(image, *ear, e, d) / d;
                            click(&mut sides[2 * s + e], t * RATE, level);
                        }
                    }
                }
            }
        }
    }
    if !room.open {
        // What so many images would have come to, as they are heard.
        let power = 4.0 * PI * SOUND / volume / RATE * HEARD;
        let first = 2.0 * room.size.iter().copied().fold(f32::MAX, f32::min) / SOUND * 0.3;
        let noise = noise(n, 0.3 * SOUND / (2.0 * room.ears[0]).max(0.2), dice);
        for (side, noise) in sides.iter_mut().zip(noise) {
            for (k, (x, noise)) in side.iter_mut().zip(noise).enumerate() {
                let t = k as f32 / RATE;
                let one_by_one = counted(t);
                let scattered = room.rough * ease((t / (first + t0)).min(1.0));
                let rest = (1.0 - one_by_one * one_by_one).max(0.5 * scattered);
                *x += noise * (power * rest).sqrt();
            }
        }
    }
    die_away(&mut sides, &room.times);
    sides
}

/// How well an ear, or a microphone, hears what is at `image`: they are turned
/// outwards by an eighth of a turn, and hear less behind them.
fn heard(image: [f32; 3], ear: [f32; 3], e: usize, d: f32) -> f32 {
    let out = if e == 0 { -0.707 } else { 0.707 };
    let cos = ((image[0] - ear[0]) * out - (image[1] - ear[1]) * 0.707) / d;
    0.6 + 0.4 * cos
}

/// The power of that over all directions.
const HEARD: f32 = 0.6 * 0.6 + 0.4 * 0.4 / 3.0;

pub(super) fn plate(times: &Times, across: f32, dice: &mut Dice) -> Vec<Vec<f32>> {
    let mut sides = noise(long_enough(times), 50.0, dice);
    let mut each = Vec::new();
    weigh(&mut sides, RATE, |t, bin, gains| {
        if each.is_empty() {
            each.extend((0..gains.len()).map(|k| {
                let hz = (k as f32 * bin).max(20.0);
                // A wave in a plate goes as fast as the root of its frequency.
                (
                    6.907_755 / between(times, hz),
                    across * (1_000.0 / hz).sqrt(),
                )
            }));
        }
        for (g, (by, first)) in gains.iter_mut().zip(&each) {
            let there = ease(((t - first) / (0.5 * first + 0.002)).clamp(0.0, 1.0));
            *g = there * alike::exp(-by * t);
        }
    });
    sides
}

/// Springs, each a delay that goes round and that holds high notes back the
/// more, the nearer they are to the highest that gets through. Worked out as
/// what each frequency does, which can be written down.
pub(super) fn spring(seconds: f32, turns: [f32; 3], top: f32, dice: &mut Dice) -> Vec<Vec<f32>> {
    let n = 1usize << 18;
    let fourier = Fourier::new(n);
    let half = n / 2;
    let mut sides = Vec::new();
    for _ in 0..2 {
        let mut z = [vec![0.0f32; n], vec![0.0f32; n]];
        for side in 0..2 {
            let (mut re, mut im) = (vec![0.0f32; half], vec![0.0f32; half]);
            for (k, turn) in turns.iter().enumerate() {
                let turn = 0.001 * turn * (1.0 + 0.012 * dice.either());
                let top = top * (1.0 + 0.04 * dice.either());
                let level = [1.0, 0.8, 0.65][k] * if (k + side) % 2 == 0 { 1.0 } else { -1.0 };
                // No spring is wound evenly: every echo smears it a little more.
                let (mut uneven, mut wander) = (0.0f32, 0.0f32);
                for b in 1..half {
                    let hz = b as f32 * RATE / n as f32;
                    wander += (dice.either() - 0.004 * wander) * 0.02;
                    uneven += wander * 0.002;
                    let x = hz / top;
                    if x >= 0.999 {
                        break;
                    }
                    // How far round it is after one way through.
                    let phase = PI * turn * top * alike::asin(x) + uneven;
                    // Less gets through near the top, and it dies away sooner.
                    let lasts = seconds * (1.0 - 0.6 * x * x);
                    let keep = alike::powf(10.0, -3.0 * turn / lasts);
                    let (s, c) = (alike::sin(phase), alike::cos(phase));
                    // Once through, and then every time round: e / (1 - k e²).
                    let (s2, c2) = (2.0 * s * c, c * c - s * s);
                    let (dr, di) = (1.0 - keep * c2, keep * s2);
                    let power = dr * dr + di * di;
                    let (nr, ni) = (c, -s);
                    let low = (hz / 120.0).min(1.0).powi(2);
                    let g = level * low * (1.0 - x * x).sqrt();
                    re[b] += g * (nr * dr + ni * di) / power;
                    im[b] += g * (ni * dr - nr * di) / power;
                }
            }
            // Both real signals in one transform.
            for b in 1..half {
                let (r, i) = (re[b], im[b]);
                let m = n - b;
                match side {
                    0 => {
                        z[0][b] += r;
                        z[1][b] += i;
                        z[0][m] += r;
                        z[1][m] -= i;
                    }
                    _ => {
                        z[0][b] -= i;
                        z[1][b] += r;
                        z[0][m] += i;
                        z[1][m] += r;
                    }
                }
            }
        }
        let mut spare = [vec![0.0f32; n], vec![0.0f32; n]];
        fourier.back(Lanes::here(), &mut z, &mut spare);
        let long = samples(2.2 * seconds).min(n);
        sides.extend(z.map(|mut s| {
            s.truncate(long);
            s
        }));
    }
    sides
}

pub(super) fn trees(dice: &mut Dice) -> Vec<Vec<f32>> {
    let n = samples(2.0);
    let mut sides = vec![vec![0.0f32; n]; 4];
    // Rings of ever more trunks, each further, and hidden behind the nearer.
    for tree in 0..2_600 {
        let t = 0.012 + 1.6 * alike::powf((tree as f32 + dice.next()) / 2_600.0, 0.75);
        let level = alike::powf(t, -1.6) * alike::exp(-t / 0.35) * (0.4 + 0.6 * dice.next());
        // From one side or the other.
        let pan = dice.next();
        let (a, b) = (alike::cos(pan * PI / 2.0), alike::sin(pan * PI / 2.0));
        let later = 0.0006 * (pan - 0.5) * RATE;
        for s in 0..2 {
            let at = (t + 0.004 * dice.either()) * RATE;
            click(&mut sides[2 * s], at + later, level * a);
            click(&mut sides[2 * s + 1], at - later, level * b);
        }
    }
    // A trunk only stops what is shorter than it is wide, and leaves and air
    // take the top.
    weigh(&mut sides, RATE, |t, bin, gains| {
        for (k, g) in gains.iter_mut().enumerate() {
            let hz = k as f32 * bin;
            let low = 1.0 / (1.0 + (380.0 / hz.max(1.0)).powi(2));
            *g = low.sqrt() * alike::exp(-t * alike::powf(hz / 5_000.0, 1.4));
        }
    });
    sides
}

/// Walls a long way off: when each comes back, how loud, and over how long.
pub(super) fn slaps_of(slaps: &[(f32, f32, f32)], dice: &mut Dice) -> Vec<Vec<f32>> {
    let last = slaps.last().map_or(0.0, |s| s.0 + 7.0 * s.2);
    let n = samples(last + 0.1);
    let mut sides = noise(n, 200.0, dice);
    for (e, side) in sides.iter_mut().enumerate() {
        // Each side is a few metres nearer to some of them.
        let shifts: Vec<f32> = slaps.iter().map(|_| 0.003 * dice.either()).collect();
        let shift = |k: usize| if e % 2 == 0 { shifts[k] } else { -shifts[k] };
        for (k, x) in side.iter_mut().enumerate() {
            let t = k as f32 / RATE;
            let level = |(k, (at, level, wide)): (usize, &(f32, f32, f32))| {
                let t = (t - at - shift(k)) / wide;
                let shape = if t < 0.0 {
                    0.0
                } else {
                    ease((t * 12.0).min(1.0)) * alike::exp(-2.5 * t)
                };
                level * shape * (0.012 / wide).sqrt()
            };
            *x *= slaps.iter().enumerate().map(level).sum::<f32>();
        }
    }
    weigh(&mut sides, RATE, |t, bin, gains| {
        for (k, g) in gains.iter_mut().enumerate() {
            let hz = k as f32 * bin;
            *g = alike::exp(-(0.1 + t) * alike::powf(hz / 5_000.0, 1.3));
        }
    });
    sides
}

/// `sides` through a filter that is `gain` at each frequency and nothing else,
/// all at once.
fn sift(sides: &mut [Vec<f32>], gain: impl Fn(f32) -> f32) {
    let n = sides[0].len().next_power_of_two();
    let fourier = Fourier::new(n);
    let gains: Vec<f32> = (0..=n / 2)
        .map(|k| gain(k as f32 * RATE / n as f32))
        .collect();
    let mut spare = [vec![0.0f32; n], vec![0.0f32; n]];
    for pair in sides.chunks_mut(2) {
        let long = pair[0].len();
        let mut z = [0, 1].map(|s| {
            let mut x = pair[s].clone();
            x.resize(n, 0.0);
            x
        });
        fourier.forward(Lanes::here(), &mut z, &mut spare);
        for part in &mut z {
            for k in 0..n {
                part[k] *= gains[k.min(n - k)] / n as f32;
            }
        }
        fourier.back(Lanes::here(), &mut z, &mut spare);
        for (side, z) in pair.iter_mut().zip(z) {
            side.copy_from_slice(&z[..long]);
        }
    }
}

pub(super) fn strings(dice: &mut Dice) -> Vec<Vec<f32>> {
    let mut sides = noise(samples(8.0), 60.0, dice);
    sift(&mut sides, |hz| {
        // How far it is from the nearest note, in semitones.
        let note = 12.0 * alike::log2(hz.max(1.0) / 440.0);
        let off = note - note.round();
        // Strings are narrower than notes, and as narrow in hertz up and down
        // the keyboard as they ring as long.
        let wide = 0.06 + 9.0 / hz.max(30.0);
        let on = alike::exp(-(off / wide).powi(2));
        let there = ease(((hz - 35.0) / 40.0).clamp(0.0, 1.0));
        (0.08 + on) * there * (300.0 / (300.0 + hz)).sqrt()
    });
    die_away(&mut sides, &times(4.2, 1.5, 0.22));
    for side in &mut sides {
        for (k, x) in side.iter_mut().enumerate().take(samples(0.05)) {
            *x *= ease(k as f32 / samples(0.05) as f32);
        }
    }
    sides
}

pub(super) fn glass(dice: &mut Dice) -> Vec<Vec<f32>> {
    let mut sides = noise(samples(LONGEST), 60.0, dice);
    weigh(&mut sides, RATE, |t, bin, gains| {
        for (k, g) in gains.iter_mut().enumerate() {
            let hz = (k as f32 * bin).max(30.0);
            let octaves = alike::log2(hz / CENTRES[1]).clamp(0.0, 7.5);
            let comes = 0.02 + 0.13 * octaves;
            let lasts = 0.8 + 0.75 * octaves;
            // And a glitter: each octave brightens and dims at its own rate.
            let glitter = 1.0 + 0.5 * alike::sin(t * (2.1 + 0.37 * octaves) * 6.28 + octaves * 9.0);
            *g = ease((t / comes).min(1.0))
                * alike::exp(-6.907_755 * t / lasts)
                * glitter
                * (900.0 / (900.0 + hz)).sqrt();
        }
    });
    sides
}
