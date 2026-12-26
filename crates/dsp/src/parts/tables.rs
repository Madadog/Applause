//! **The wavetables that come with it**, each worked out from a formula: waves
//! that are useful to an oscillator that is pushed about by others, or pushes
//! them.
//!
//! There are four kinds of reason for a wave to be here. Some have been in FM
//! machines since the eighties: the eight waves of the four-operator ones, which
//! are what is left of a sine when parts of it are cut off, turned over, squared
//! or squeezed. Some are a second way to the same end: a sine whose phase is bent
//! (Casio's), a sine folded over, or one that has been through FM already, so
//! that one operator does the work of two. Some have a peak in their spectrum
//! that moves as one goes through them, which is what a mouth does and an
//! operator by itself cannot. And some are plain sums of harmonics.
//!
//! A table's number is saved in projects, so new ones go at the end of [`LIST`].
//! They are worked out all at once the first time anything asks ([`ready`]), which
//! takes about a tenth of a second and is never on the audio thread, and are
//! shared from then on.

use std::f64::consts::{PI, TAU};
use std::sync::LazyLock;

use super::bank::{harmonics, Bank, Loud, Partials};

/// One of them, as it is listed.
pub struct Table {
    pub name: &'static str,
    /// The heading it is under.
    pub family: &'static str,
    /// What going through it does.
    pub about: &'static str,
    frames: usize,
    /// How many harmonics it is kept with.
    most: usize,
    /// The harmonics of a frame, `t` from the first, 0, to the last, 1.
    make: fn(t: f64, most: usize) -> Partials,
}

pub const FAMILIES: [&str; 6] = ["Plain", "Sines", "Bent", "Voices", "Stacks", "Synced"];

/// The one that is a sine and nothing else, for whoever has a quicker way to
/// one than reading it.
pub const SINE: usize = 0;

macro_rules! tables {
    ($($family:literal: [$($name:literal, $about:literal, $frames:literal, $most:literal, $make:expr;)*])*) => {
        &[$($(Table {
            name: $name,
            family: $family,
            about: $about,
            frames: $frames,
            most: $most,
            make: $make,
        },)*)*]
    };
}

pub static LIST: &[Table] = tables! {
    "Plain": [
        "Sine", "Nothing to go through", 1, 256, |_, most| only(most, &[(1, 1.0)]);
        "Four corners", "From a sine to a triangle, a square and a saw", 4, 512, corners;
        "Soft square", "From a sine to a square", 9, 256, soft_square;
        "Soft saw", "From a sine to a saw", 9, 512, soft_saw;
        "Pulse", "From a square to a thin pulse", 12, 512, pulse;
    ]
    "Sines": [
        "Eight", "The eight waves of four-operator machines, one after another", 8, 256, eight;
        "Half sine", "A sine with less and less of its lower half", 9, 256, half_sine;
        "Whole sine", "A sine with its lower half turned over", 2, 256, |t, most| {
            harmonics(most, |x| s(x) * (1.0 - t) + s(x).abs() * t)
        };
        "Sine powers", "Thinner and thinner peaks", 7, 256, powers;
        "Burst", "One turn, in less and less of the cycle", 9, 256, burst;
        "Odd sines", "The odd harmonics, one more at a time", 8, 256, |t, most| stack(t, most, 8, 2);
        "Even sines", "The first and the even harmonics, one more at a time", 8, 256, evens;
        "One harmonic", "Each of the first sixteen, by itself", 16, 256, one_harmonic;
    ]
    "Bent": [
        "Bent saw", "A sine hurried through its first half: from dark to bright", 9, 512, bent_saw;
        "Bent square", "A sine that waits at the top and the bottom", 9, 256, bent_square;
        "Bent pulse", "A sine squeezed into part of the cycle", 9, 512, bent_pulse;
        "Resonant saw", "A peak that climbs, over a saw", 16, 256, |t, most| {
            resonant(t, most, |x| 1.0 - x)
        };
        "Resonant triangle", "A peak that climbs, over a triangle", 16, 256, |t, most| {
            resonant(t, most, |x| 1.0 - (2.0 * x - 1.0).abs())
        };
        "Resonant block", "A peak that climbs, over a square", 16, 256, |t, most| {
            resonant(t, most, |x| ((1.0 - x) * 2.0).min(1.0))
        };
        "Folded sine", "A sine turned back on itself more and more", 12, 256, |t, most| {
            harmonics(most, |x| (s(x) * (0.3 + 11.0 * t)).sin())
        };
    ]
    "Voices": [
        "Vowels", "oo, oh, ah, eh, ee", 9, 256, vowels;
        "One formant", "A peak that climbs the harmonics", 16, 256, one_formant;
        "Two formants", "One peak climbs as another falls", 13, 256, two_formants;
    ]
    "Stacks": [
        "Organ", "More and more drawbars", 8, 256, organ;
        "Metal", "Harmonics far apart, more and more of them", 8, 256, metal;
        "Octaves", "Octaves, one more at a time", 6, 256, |t, most| {
            let n = count(t, 6);
            only(most, &std::array::from_fn::<_, 6, _>(|k| (1 << k, on(k, n))))
        };
        "Grit", "Eight chance cycles, each brighter", 8, 256, grit;
        "Steps", "A sine in fewer and fewer steps", 5, 512, |t, most| {
            let steps = f64::from(64u32 >> count(t, 5));
            harmonics(most, |x| s(((x * steps).floor() + 0.5) / steps))
        };
    ]
    "Synced": [
        "Synced sine", "A sine begun again before it is done", 15, 256, |t, most| {
            let times = 1.0 + 7.0 * t;
            // Let down at the end, so that beginning again is not an edge.
            harmonics(most, |x| (TAU * x * times).sin() * (1.0 - x.powi(6)))
        };
        "Synced saw", "A saw begun again before it is done", 15, 512, |t, most| {
            let times = 1.0 + 7.0 * t;
            harmonics(most, |x| 1.0 - 2.0 * (x * times).fract())
        };
        "FM one to one", "A sine that has been pushed by its like", 12, 256, |t, most| {
            harmonics(most, |x| (TAU * x + 8.0 * t * t.sqrt() * s(x)).sin())
        };
        "FM one to two", "A sine pushed by one an octave up", 12, 256, |t, most| {
            harmonics(most, |x| (TAU * x + 6.0 * t * t.sqrt() * s(2.0 * x)).sin())
        };
    ]
};

/// Work them all out, if nobody has yet. For whoever will want them on the
/// audio thread later.
pub fn ready() {
    LazyLock::force(&BANKS);
}

static BANKS: LazyLock<Vec<Bank>> = LazyLock::new(|| {
    std::thread::scope(|on| {
        let each: Vec<_> = LIST.iter().map(|t| on.spawn(|| build(t))).collect();
        let done = each.into_iter().map(|t| t.join().expect("a table"));
        done.collect()
    })
});

fn build(t: &Table) -> Bank {
    let last = (t.frames - 1).max(1) as f64;
    let frames: Vec<Partials> = (0..t.frames)
        .map(|k| (t.make)(k as f64 / last, t.most))
        .collect();
    Bank::new(&frames, t.most, Loud::Alike)
}

/// The table numbered `n`, or the last of them.
#[inline]
pub fn bank(n: usize) -> &'static Bank {
    &BANKS[n.min(LIST.len() - 1)]
}

/// Which table a parameter at `v` means.
pub fn at(v: f32) -> usize {
    (v.max(0.0).round() as usize).min(LIST.len() - 1)
}

/// What they are called, as a choice wants them.
pub fn names() -> Vec<&'static str> {
    LIST.iter().map(|t| t.name).collect()
}

/// And where in that list each family begins.
pub fn groups() -> Vec<(f32, String)> {
    let first = |f: &&str| LIST.iter().position(|t| t.family == *f);
    let each = FAMILIES
        .iter()
        .filter_map(|f| Some((first(f)? as f32, f.to_string())));
    each.collect()
}

// -- the formulas; `x` is how far round it is, 0 to 1 --

fn s(x: f64) -> f64 {
    (TAU * x).sin()
}

/// These harmonics, by number, and nothing else.
fn only(most: usize, which: &[(usize, f64)]) -> Partials {
    let mut out = vec![[0.0; 2]; most];
    for &(k, level) in which {
        if (1..=most).contains(&k) {
            out[k - 1][1] += level as f32;
        }
    }
    out
}

/// Which of `n` frames `t` is, from 0.
fn count(t: f64, n: usize) -> usize {
    (t * (n - 1) as f64).round() as usize
}

/// Whether the `k`th of a stack is in yet.
fn on(k: usize, n: usize) -> f64 {
    match k <= n {
        true => 1.0 / (1.0 + k as f64).sqrt(),
        false => 0.0,
    }
}

fn corners(t: f64, most: usize) -> Partials {
    let sines = |f: &dyn Fn(f64) -> f64| {
        let each = (1..=most).map(|k| [0.0, f(k as f64) as f32]);
        each.collect::<Partials>()
    };
    let odd = |k: f64| k % 2.0;
    match count(t, 4) {
        0 => only(most, &[(1, 1.0)]),
        1 => sines(&|k| odd(k) * (k * PI * 0.5).sin() / (k * k)),
        2 => sines(&|k| odd(k) / k),
        _ => sines(&|k| 1.0 / k),
    }
}

fn soft_square(t: f64, most: usize) -> Partials {
    let hard = 0.1 * 200f64.powf(t);
    harmonics(most, |x| (hard * s(x)).tanh())
}

fn soft_saw(t: f64, most: usize) -> Partials {
    let r = 1.0 - (1.0 - t).powi(2) * 0.999;
    let each = (1..=most).map(|k| [0.0, (r.powi(k as i32 - 1) / k as f64) as f32]);
    each.collect()
}

fn pulse(t: f64, most: usize) -> Partials {
    let wide = 0.5 * 0.06f64.powf(t);
    let each = (1..=most).map(|k| {
        let k = k as f64;
        // About the middle of the pulse, turned so that it begins with it.
        let (level, turn) = ((PI * k * wide).sin() / k, PI * k * wide);
        [(level * turn.cos()) as f32, (level * turn.sin()) as f32]
    });
    each.collect()
}

fn eight(t: f64, most: usize) -> Partials {
    let wave = count(t, 8);
    harmonics(most, |x| {
        let squared = |y: f64| y * y.abs();
        let first = x < 0.5;
        match wave {
            0 => s(x),
            1 => squared(s(x)),
            2 => s(x).max(0.0),
            3 => squared(s(x)).max(0.0),
            4 if first => s(2.0 * x),
            5 if first => squared(s(2.0 * x)),
            6 if first => s(2.0 * x).abs(),
            7 if first => squared(s(2.0 * x)).abs(),
            _ => 0.0,
        }
    })
}

fn half_sine(t: f64, most: usize) -> Partials {
    let floor = -1.0 + 1.85 * t;
    harmonics(most, |x| s(x).max(floor))
}

fn powers(t: f64, most: usize) -> Partials {
    let power = 24f64.powf(t);
    harmonics(most, |x| s(x).abs().powf(power).copysign(s(x)))
}

fn burst(t: f64, most: usize) -> Partials {
    let long = 0.1f64.powf(t);
    harmonics(most, |x| if x < long { s(x / long) } else { 0.0 })
}

/// The first `n` harmonics that are `every` apart, as many of them as `t` says.
fn stack(t: f64, most: usize, n: usize, every: usize) -> Partials {
    let now = count(t, n);
    let which: Vec<_> = (0..n).map(|k| (1 + k * every, on(k, now))).collect();
    only(most, &which)
}

fn evens(t: f64, most: usize) -> Partials {
    let now = count(t, 8);
    let which: Vec<_> = (0..8).map(|k| ((2 * k).max(1), on(k, now))).collect();
    only(most, &which)
}

fn one_harmonic(t: f64, most: usize) -> Partials {
    only(most, &[(1 + count(t, 16), 1.0)])
}

/// Half of the cycle's turn over by `knee`, the other half in the rest of it.
fn hurried(x: f64, knee: f64) -> f64 {
    match x < knee {
        true => 0.5 * x / knee,
        false => 0.5 + 0.5 * (x - knee) / (1.0 - knee),
    }
}

fn bent_saw(t: f64, most: usize) -> Partials {
    let knee = 0.5 * 0.03f64.powf(t);
    harmonics(most, |x| -(TAU * hurried(x, knee)).cos())
}

fn bent_square(t: f64, most: usize) -> Partials {
    let quick = 0.03f64.powf(t);
    harmonics(most, |x| {
        // Each half: there in the first part of it, and then it waits.
        let (half, part) = ((x * 2.0).floor(), (x * 2.0).fract());
        -(PI * (half + (part / quick).min(1.0))).cos()
    })
}

fn bent_pulse(t: f64, most: usize) -> Partials {
    let quick = 0.05f64.powf(t);
    harmonics(most, |x| -(TAU * (x / quick).min(1.0)).cos())
}

/// A sine that goes round more times than the cycle does, begun again with it,
/// under a window that has nothing left at the end, where it is cut.
fn resonant(t: f64, most: usize, window: fn(f64) -> f64) -> Partials {
    let times = 1.0 + 15.0 * t;
    harmonics(most, |x| (1.0 - (TAU * times * x).cos()) * window(x))
}

/// What a tube with these resonances (Hz, width, both) lets through of a
/// buzz a low voice makes, each harmonic with its own phase.
fn mouth(most: usize, formants: &[(f64, f64)], falls: f64) -> Partials {
    /// The pitch the vowel is right at.
    const VOICE: f64 = 130.8;
    let each = (1..=most).map(|k| {
        let hz = k as f64 * VOICE;
        let (mut re, mut im) = ((k as f64).powf(-falls), 0.0);
        for &(at, wide) in formants {
            let r = hz / at;
            let (a, b) = (1.0 - r * r, r * wide / at);
            let by = a * a + b * b;
            (re, im) = ((re * a + im * b) / by, (im * a - re * b) / by);
        }
        [re as f32, im as f32]
    });
    each.collect()
}

fn vowels(t: f64, most: usize) -> Partials {
    /// The first four resonances of a man's oo, oh, ah, eh and ee.
    const EACH: [[f64; 4]; 5] = [
        [310.0, 870.0, 2250.0, 3300.0],
        [450.0, 850.0, 2500.0, 3400.0],
        [710.0, 1150.0, 2550.0, 3450.0],
        [540.0, 1800.0, 2500.0, 3500.0],
        [280.0, 2250.0, 2950.0, 3600.0],
    ];
    const WIDE: [f64; 4] = [60.0, 80.0, 110.0, 160.0];
    let at = t * 4.0;
    let first = (at as usize).min(3);
    let part = at - first as f64;
    // Half way from one to the next by ear and not by the ruler.
    let between = |k: usize| EACH[first][k].powf(1.0 - part) * EACH[first + 1][k].powf(part);
    let formants: [_; 4] = std::array::from_fn(|k| (between(k), WIDE[k]));
    mouth(most, &formants, 0.4)
}

fn one_formant(t: f64, most: usize) -> Partials {
    let peak = 32f64.powf(t);
    let each = (1..=most).map(|k| {
        let off = (k as f64 - peak) / (0.6 + 0.22 * peak);
        [0.0, ((-off * off).exp() + 0.12 / k as f64) as f32]
    });
    each.collect()
}

fn two_formants(t: f64, most: usize) -> Partials {
    let climbs = 260.0 * 11f64.powf(t);
    let falls = 3_400.0 * 0.16f64.powf(t);
    mouth(
        most,
        &[(climbs, 70.0), (falls, 120.0), (3_700.0, 300.0)],
        0.5,
    )
}

fn organ(t: f64, most: usize) -> Partials {
    const BARS: [(usize, f64); 8] = [
        (1, 1.0),
        (2, 0.9),
        (3, 0.8),
        (4, 0.7),
        (6, 0.55),
        (8, 0.6),
        (5, 0.4),
        (12, 0.35),
    ];
    only(most, &BARS[..=count(t, 8)])
}

fn metal(t: f64, most: usize) -> Partials {
    const APART: [usize; 9] = [1, 4, 7, 11, 13, 18, 23, 29, 37];
    let now = count(t, 8) + 1;
    let which = APART.iter().enumerate();
    let which: Vec<_> = which.map(|(k, h)| (*h, on(k, now))).collect();
    only(most, &which)
}

fn grit(t: f64, most: usize) -> Partials {
    // The same chance every time.
    let mut seed = 0x2545_f491_u32 ^ (count(t, 8) as u32 * 0x01c8_7779);
    let mut chance = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        f64::from(seed) / f64::from(u32::MAX)
    };
    let falls = 1.6 - 1.4 * t;
    let each = (1..=most).map(|k| {
        let (level, turn) = (0.2 + 0.8 * chance(), TAU * chance());
        let level = level * (k as f64).powf(-falls);
        [(level * turn.cos()) as f32, (level * turn.sin()) as f32]
    });
    each.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_is_there_level_and_has_no_step_from_one_frame_to_the_next() {
        let began = std::time::Instant::now();
        ready();
        let size: usize = (0..LIST.len()).map(|n| bank(n).size()).sum();
        println!(
            "{} tables, {} frames, {:.1} MB, {:?}",
            LIST.len(),
            LIST.iter().map(|t| t.frames).sum::<usize>(),
            size as f64 / 1e6,
            began.elapsed()
        );
        for (n, t) in LIST.iter().enumerate() {
            assert!(FAMILIES.contains(&t.family), "{}", t.name);
            assert_eq!(LIST.iter().filter(|o| o.name == t.name).count(), 1);
            let bank = bank(n);
            assert_eq!(bank.frames(), t.frames, "{}", t.name);
            for f in 0..=4 * (t.frames - 1) {
                let along = f as f32 / (4 * (t.frames - 1)).max(1) as f32;
                let wave: Vec<f32> = (0..512)
                    .map(|k| bank.drawn(along, k as f32 / 512.0))
                    .collect();
                let peak = wave.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                let mean = wave.iter().sum::<f32>() / 512.0;
                let fine = (0.2..1.01).contains(&peak);
                assert!(fine, "{} at {along}: {peak}", t.name);
                assert!(mean.abs() < 0.02, "{} at {along}: {mean}", t.name);
            }
        }
    }

    /// The first harmonic is there in all but those that are for something
    /// else, so that an operator set to one of them has the pitch it says.
    #[test]
    fn a_table_begins_at_its_own_pitch() {
        for t in LIST {
            let first = (t.make)(0.0, t.most);
            let level = |k: usize| (first[k][0].powi(2) + first[k][1].powi(2)).sqrt();
            let most = (0..64).map(level).fold(0.0f32, f32::max);
            assert!(level(0) > 0.2 * most, "{}: {} of {most}", t.name, level(0));
        }
    }

    #[test]
    #[ignore = "writes a file"]
    fn draw_them_all() {
        let mut out = String::new();
        for (n, t) in LIST.iter().enumerate() {
            for f in 0..t.frames {
                let along = f as f32 / (t.frames - 1).max(1) as f32;
                let wave =
                    (0..256).map(|k| format!("{:.4}", bank(n).drawn(along, k as f32 / 256.0)));
                out += &format!("{}\t{f}\t{}\n", t.name, wave.collect::<Vec<_>>().join(","));
            }
        }
        std::fs::write(std::env::var("OUT").unwrap(), out).unwrap();
    }
}
