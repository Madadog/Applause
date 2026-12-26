//! **The wavetables it comes with**: those every synthesiser here shares
//! ([`crate::parts::tables`]), and more, for one that is mostly listened to
//! by itself and slowly swept: long roads from dark to bright, mouths,
//! machines, instruments, and basses with something going on over them.
//!
//! All of them are worked out from the formulas below. A table's number is
//! saved in projects, so new ones go at the end of [`LIST`]; that is also why
//! the shared ones are named here one by one and not taken as they come. Number
//! 0 is the oscillator's own, which somebody has drawn: see
//! [`super::own`].

use std::f64::consts::{PI, TAU};
use std::sync::LazyLock;

use crate::parts::bank::{harmonics, Bank, Loud, Partials};
use crate::parts::tables as shared;

/// Where a table is from.
enum Origin {
    Own,
    /// By its number among the shared ones.
    Shared(usize),
    Made {
        frames: usize,
        /// How many harmonics it is kept with.
        most: usize,
        make: Make,
    },
}

/// The harmonics of a frame, `t` from the first, 0, to the last, 1.
type Make = fn(t: f64, most: usize) -> Partials;

pub struct Table {
    pub name: &'static str,
    pub family: &'static str,
    /// What going through it does.
    pub about: &'static str,
    from: Origin,
}

/// The oscillator's own.
pub const OWN: usize = 0;
/// The one a new sound begins with.
pub const FIRST: usize = 1;

const fn shared(family: &'static str, n: usize) -> Table {
    let t = &shared::LIST[n];
    Table {
        name: t.name,
        family,
        about: t.about,
        from: Origin::Shared(n),
    }
}

const fn made(
    family: &'static str,
    name: &'static str,
    about: &'static str,
    frames: usize,
    most: usize,
    make: Make,
) -> Table {
    Table {
        name,
        family,
        about,
        from: Origin::Made { frames, most, make },
    }
}

pub static LIST: LazyLock<Vec<Table>> = LazyLock::new(|| {
    let mut all = vec![Table {
        name: "My own",
        family: "Mine",
        about: "What you draw, or make of a recording",
        from: Origin::Own,
    }];
    all.extend([1, 2, 3, 4, 0].map(|n| shared("Plain", n)));
    all.extend([
        made(
            "Plain",
            "Saw to square",
            "A saw whose even harmonics go",
            9,
            512,
            saw_to_square,
        ),
        made(
            "Plain",
            "Triangle to saw",
            "The one leans over into the other",
            12,
            512,
            leaning,
        ),
        made(
            "Plain",
            "Two saws",
            "A second saw slides away from the first",
            17,
            512,
            two_saws,
        ),
    ]);
    all.extend((5..13).map(|n| shared("Sines", n)));
    all.extend([
        made(
            "Sweeps",
            "Opening",
            "A low pass opens over a saw",
            24,
            512,
            |t, m| swept(t, m, 1.0, |k| 1.0 / k),
        ),
        made(
            "Sweeps",
            "Opening with a peak",
            "The same with a resonance",
            32,
            512,
            |t, m| swept(t, m, 7.0, |k| 1.0 / k),
        ),
        made(
            "Sweeps",
            "Hollow with a peak",
            "And over a square",
            32,
            512,
            |t, m| swept(t, m, 9.0, |k| k % 2.0 / k),
        ),
        made(
            "Sweeps",
            "Closing in",
            "From all harmonics to a high few",
            24,
            256,
            closing,
        ),
        made(
            "Sweeps",
            "Comb",
            "Gaps that move through a saw",
            24,
            512,
            comb,
        ),
        made(
            "Sweeps",
            "Swirl",
            "A saw whose harmonics turn, each further",
            24,
            512,
            swirl,
        ),
        made(
            "Sweeps",
            "Unwinding",
            "A click that is drawn out into a chirp",
            24,
            512,
            unwinding,
        ),
    ]);
    all.extend((13..20).map(|n| shared("Bent", n)));
    all.extend([
        made(
            "Bent",
            "Folded triangle",
            "A triangle folded until it is a crowd",
            24,
            512,
            folded,
        ),
        made(
            "Bent",
            "Wrung",
            "A sine turned by its own second harmonic",
            20,
            256,
            wrung,
        ),
        made(
            "Bent",
            "Rubber",
            "A sine stretched and let go",
            16,
            256,
            rubber,
        ),
    ]);
    all.extend((20..23).map(|n| shared("Voices", n)));
    all.extend([
        made(
            "Voices",
            "Choir",
            "ah, oh, oo and back by way of ee",
            17,
            512,
            choir,
        ),
        made(
            "Voices",
            "Whisper to shout",
            "A breath that becomes a voice",
            16,
            512,
            shout,
        ),
        made(
            "Voices",
            "Talk box",
            "A saw through a mouth that says yeah",
            17,
            512,
            talk_box,
        ),
        made(
            "Voices",
            "Throat",
            "Three narrow peaks over a growl",
            20,
            512,
            throat,
        ),
        made(
            "Voices",
            "Machine speech",
            "Vowels with their edges cut off",
            16,
            256,
            machine,
        ),
    ]);
    all.extend((23..28).map(|n| shared("Stacks", n)));
    all.extend([
        made(
            "Stacks",
            "Odd to even",
            "The odd harmonics hand over to the even",
            13,
            256,
            odd_to_even,
        ),
        made(
            "Stacks",
            "Primes",
            "The prime harmonics, more and more of them",
            16,
            256,
            primes,
        ),
        made(
            "Stacks",
            "Fifths and octaves",
            "What a tuned organ pipe rank is made of",
            9,
            256,
            ranks,
        ),
        made(
            "Stacks",
            "Bells",
            "High harmonics that sound out of tune",
            12,
            256,
            bells,
        ),
        made(
            "Stacks",
            "Glass",
            "A few harmonics far up, sliding",
            16,
            256,
            glass,
        ),
    ]);
    all.extend((28..32).map(|n| shared("Synced", n)));
    all.extend([
        made(
            "Synced",
            "Synced triangle",
            "A triangle begun again too soon",
            24,
            512,
            |t, m| {
                let times = 1.0 + 11.0 * t;
                harmonics(m, |x| tri(x * times))
            },
        ),
        made(
            "Synced",
            "Synced pulse",
            "And a thin pulse",
            24,
            512,
            |t, m| {
                let times = 1.0 + 9.0 * t;
                harmonics(m, |x| {
                    if (x * times).fract() < 0.3 {
                        1.0
                    } else {
                        -0.43
                    }
                })
            },
        ),
        made(
            "Synced",
            "Soft landing",
            "Synced, and faded before it is cut",
            24,
            256,
            |t, m| {
                let times = 1.0 + 15.0 * t;
                harmonics(m, |x| (TAU * x * times).sin() * (PI * x).sin())
            },
        ),
        made(
            "Basses",
            "Round to growl",
            "A sine that finds its teeth",
            20,
            512,
            growl,
        ),
        made(
            "Basses",
            "Hollow",
            "A square with its middle taken out",
            14,
            512,
            hollow,
        ),
        made(
            "Basses",
            "Two of them",
            "Two saws beating, held still",
            24,
            512,
            beating,
        ),
        made(
            "Basses",
            "Knock",
            "The first few harmonics, then a knock of high ones",
            16,
            256,
            knock,
        ),
        made("Basses", "Tar", "Overdriven, more and more", 16, 512, tar),
        made(
            "Basses",
            "Scraped",
            "FM of a high ratio, slowly turned up",
            24,
            512,
            scraped,
        ),
        made(
            "Digital",
            "Bits",
            "A saw in fewer and fewer bits",
            10,
            512,
            bits,
        ),
        made(
            "Digital",
            "Exclusive or",
            "A ramp with its bits crossed with another's",
            16,
            512,
            crossed,
        ),
        made(
            "Digital",
            "Square waves",
            "The Walsh functions, in order",
            16,
            512,
            walsh,
        ),
        made(
            "Digital",
            "Shift register",
            "Noise that is the same every time round",
            12,
            512,
            register,
        ),
        made(
            "Digital",
            "Skipping",
            "A sine read in jumps",
            14,
            512,
            skipping,
        ),
        made("Digital", "Broken", "Pieces of six waves", 16, 512, broken),
        made(
            "Digital",
            "Chirps",
            "Up through the harmonics within a cycle",
            20,
            512,
            chirps,
        ),
        made(
            "Instruments",
            "Brass",
            "From soft to as hard as it goes",
            16,
            256,
            brass,
        ),
        made(
            "Instruments",
            "Reed",
            "A reed that closes for longer and longer",
            14,
            512,
            reed,
        ),
        made(
            "Instruments",
            "Bowed",
            "Where the bow is, from the bridge outwards",
            16,
            512,
            bowed,
        ),
        made(
            "Instruments",
            "Struck",
            "A string just after it is hit, and later",
            16,
            512,
            struck,
        ),
        made(
            "Instruments",
            "Pipes",
            "Stopped, half open and open",
            12,
            256,
            pipes,
        ),
        made(
            "Chance",
            "Slow drift",
            "Harmonics that each go their own way",
            24,
            256,
            drift,
        ),
        made(
            "Chance",
            "Peaks",
            "A few chance peaks, somewhere else in each frame",
            16,
            512,
            peaks,
        ),
        made(
            "Chance",
            "Clouds",
            "Whole spectra of chance, dark to bright",
            20,
            512,
            clouds,
        ),
    ]);
    all
});

/// What it is made of as it is wanted: `None` for the oscillator's own.
#[inline]
pub fn bank(n: usize) -> Option<&'static Bank> {
    match LIST.get(n)?.from {
        Origin::Own => None,
        Origin::Shared(k) => Some(shared::bank(k)),
        Origin::Made { .. } => BANKS[n].as_ref(),
    }
}

/// Work them all out, if nobody has yet. For whoever will want them on the
/// audio thread later.
pub fn ready() {
    shared::ready();
    LazyLock::force(&BANKS);
}

static BANKS: LazyLock<Vec<Option<Bank>>> = LazyLock::new(|| {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let n = next.fetch_add(1, Ordering::Relaxed);
            let Some(t) = LIST.get(n) else { break done };
            if let Origin::Made { frames, most, make } = t.from {
                let last = (frames - 1).max(1) as f64;
                let each = (0..frames).map(|k| make(k as f64 / last, most));
                let each: Vec<Partials> = each.collect();
                done.push((n, Bank::new(&each, most, Loud::Alike)));
            }
        }
    };
    let mut out: Vec<Option<Bank>> = LIST.iter().map(|_| None).collect();
    let hands = std::thread::available_parallelism().map_or(2, |n| n.get().min(8));
    std::thread::scope(|on| {
        let each: Vec<_> = (0..hands).map(|_| on.spawn(work)).collect();
        for (n, bank) in each.into_iter().flat_map(|h| h.join().expect("a table")) {
            out[n] = Some(bank);
        }
    });
    out
});

/// Which table a parameter at `v` means.
pub fn at(v: f32) -> usize {
    (v.max(0.0).round() as usize).min(LIST.len() - 1)
}

/// The one called `name`, for writing sounds down.
pub fn called(name: &str) -> usize {
    LIST.iter()
        .position(|t| t.name == name)
        .expect("a table's name")
}

/// What they are called, as a choice wants them.
pub fn names() -> Vec<&'static str> {
    LIST.iter().map(|t| t.name).collect()
}

/// And where in that list each family begins.
pub fn groups() -> Vec<(f32, String)> {
    let mut out: Vec<(f32, String)> = Vec::new();
    for (n, t) in LIST.iter().enumerate() {
        if out.last().is_none_or(|g| g.1 != t.family) {
            out.push((n as f32, t.family.into()));
        }
    }
    out
}

// -- the formulas; `x` is how far round it is, 0 to 1 --

fn s(x: f64) -> f64 {
    (TAU * x).sin()
}

/// A triangle from nothing up, as a sine goes.
fn tri(x: f64) -> f64 {
    let x = x - x.floor();
    1.0 - 4.0 * ((x + 0.25).fract() - 0.5).abs()
}

/// From one number to another by ear and not by the ruler.
fn geo(a: f64, b: f64, t: f64) -> f64 {
    a * (b / a).powf(t)
}

/// A bump of height 1 at `at`.
fn bump(x: f64, at: f64, wide: f64) -> f64 {
    let d = (x - at) / wide;
    (-d * d).exp()
}

/// A number from −1 to 1 that is the same whenever it is asked for.
fn chance(a: usize, b: usize) -> f64 {
    let mut x = (a as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (b as u64).wrapping_add(77);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x >> 11) as f64 / (1u64 << 52) as f64 - 1.0
}

/// Harmonics given as how much of a sine each is.
fn sines(most: usize, level: impl Fn(f64) -> f64) -> Partials {
    (1..=most).map(|k| [0.0, level(k as f64) as f32]).collect()
}

/// And each with how far it is turned, in turns.
fn turned(most: usize, each: impl Fn(f64) -> (f64, f64)) -> Partials {
    let one = |k: usize| {
        let (level, turn) = each(k as f64);
        let a = TAU * turn;
        [(level * a.sin()) as f32, (level * a.cos()) as f32]
    };
    (1..=most).map(one).collect()
}

fn saw_to_square(t: f64, most: usize) -> Partials {
    sines(most, |k| {
        if k % 2.0 == 1.0 {
            1.0 / k
        } else {
            (1.0 - t) / k
        }
    })
}

fn leaning(t: f64, most: usize) -> Partials {
    let top = 0.25 * (1.0 - t).powi(2);
    harmonics(most, |x| {
        // Up over `top` turns, down for the rest but as long, and up again.
        let x = x + top;
        let x = x - x.floor();
        let (up, down) = (2.0 * top, 1.0 - 2.0 * top);
        match x < up {
            true => 2.0 * x / up - 1.0,
            false => 1.0 - 2.0 * (x - up) / down,
        }
    })
}

fn two_saws(t: f64, most: usize) -> Partials {
    turned(most, |k| {
        // The sum of one and one that is late: half way between them, and
        // as loud as they agree.
        ((PI * k * 0.5 * t).cos() / k, -0.25 * k * t)
    })
}

/// A second-order low pass at a harmonic that climbs, with a peak of `q`.
fn swept(t: f64, most: usize, q: f64, level: fn(f64) -> f64) -> Partials {
    let at = geo(1.0, 160.0, t);
    let each = (1..=most).map(|k| {
        let k = k as f64;
        let r = k / at;
        let (a, b) = (1.0 - r * r, r / (0.55 + q * t.min(1.0 - t).min(0.25) * 4.0));
        let by = level(k) / (a * a + b * b);
        [(-b * by) as f32, (a * by) as f32]
    });
    each.collect()
}

fn closing(t: f64, most: usize) -> Partials {
    let (from, to) = (geo(1.0, 24.0, t), geo(96.0, 30.0, t));
    sines(most, |k| {
        let low = 1.0 / (1.0 + (from / k).powi(8));
        let high = 1.0 / (1.0 + (k / to).powi(8));
        low * high / k.sqrt() + 0.02 * (2.0 - k).max(0.0)
    })
}

fn comb(t: f64, most: usize) -> Partials {
    let late = geo(0.5, 0.02, t);
    sines(most, |k| (0.06 + (PI * k * late).cos().powi(2)) / k)
}

fn swirl(t: f64, most: usize) -> Partials {
    turned(most, |k| (1.0 / k, 0.35 * t * k.sqrt() * (k * 0.37).sin()))
}

fn unwinding(t: f64, most: usize) -> Partials {
    let last = 90.0f64;
    turned(most, |k| {
        let level = 1.0 / (1.0 + (k / last).powi(6)) / k.powf(0.35);
        (level, -t * k * k / (2.6 * last))
    })
}

fn folded(t: f64, most: usize) -> Partials {
    let by = geo(1.0, 9.0, t);
    harmonics(most, |x| tri(0.25 * by * tri(x)))
}

fn wrung(t: f64, most: usize) -> Partials {
    let by = 2.4 * t;
    harmonics(most, |x| {
        (TAU * x + by * s(2.0 * x + 0.1) + 0.6 * by * s(3.0 * x)).sin()
    })
}

fn rubber(t: f64, most: usize) -> Partials {
    let power = geo(1.0, 0.09, t);
    harmonics(most, |x| s(x.powf(power)) * (1.0 + 0.4 * t * s(7.0 * x)))
}

/// What tubes with these resonances (Hz, and how wide) make of a buzz whose
/// harmonics fall as `falls` says, for a voice at this pitch.
fn mouth(most: usize, voice: f64, formants: &[(f64, f64, f64)], falls: f64) -> Partials {
    let one = |k: usize| {
        let hz = k as f64 * voice;
        let (mut re, mut im) = (0.0, 0.0);
        for (n, &(at, wide, level)) in formants.iter().enumerate() {
            // Side by side, every other one upside down, so that there is no
            // hole between two.
            let r = hz / at;
            let (a, b) = (1.0 - r * r, r * wide / at);
            let by = level * (wide / at) / (a * a + b * b);
            let sign = if n % 2 == 0 { 1.0 } else { -1.0 };
            (re, im) = (re + sign * a * by, im - sign * b * by);
        }
        let buzz = (k as f64).powf(-falls);
        [(re * buzz) as f32, (im * buzz) as f32]
    };
    (1..=most).map(one).collect()
}

/// Resonances somewhere along a list of vowels.
fn between<const N: usize>(t: f64, each: &[[f64; N]]) -> [f64; N] {
    let at = t * (each.len() - 1) as f64;
    let k = (at as usize).min(each.len() - 2);
    std::array::from_fn(|n| geo(each[k][n], each[k + 1][n], at - k as f64))
}

fn choir(t: f64, most: usize) -> Partials {
    let [a, b, c, d] = between(
        t,
        &[
            [800.0, 1_150.0, 2_900.0, 3_900.0],
            [450.0, 800.0, 2_830.0, 3_800.0],
            [325.0, 700.0, 2_700.0, 3_800.0],
            [350.0, 2_000.0, 2_800.0, 3_600.0],
            [800.0, 1_150.0, 2_900.0, 3_900.0],
        ],
    );
    let each = [
        (a, 80.0, 1.0),
        (b, 90.0, 0.7),
        (c, 120.0, 0.35),
        (d, 130.0, 0.3),
        (4_950.0, 200.0, 0.1),
    ];
    mouth(most, 196.0, &each, 0.55)
}

fn shout(t: f64, most: usize) -> Partials {
    let each = [
        (geo(420.0, 850.0, t), 90.0, 1.0),
        (geo(1_000.0, 1_500.0, t), 120.0, 0.8),
        (2_600.0, 160.0, 0.3 + 0.7 * t),
        (3_500.0, 200.0, 0.2 + 0.8 * t),
    ];
    let mut out = mouth(most, 146.8, &each, 1.4 - 1.1 * t);
    for (k, p) in out.iter_mut().enumerate() {
        // The breath: chance turns, that settle as the voice comes in.
        let a = PI * (1.0 - t) * chance(k, 5);
        let [c, s] = p.map(f64::from);
        *p = [
            (c * a.cos() - s * a.sin()) as f32,
            (c * a.sin() + s * a.cos()) as f32,
        ];
    }
    out
}

fn talk_box(t: f64, most: usize) -> Partials {
    let [a, b, c] = between(
        t,
        &[
            [290.0, 2_300.0, 3_000.0],
            [520.0, 1_900.0, 2_600.0],
            [780.0, 1_350.0, 2_500.0],
            [700.0, 1_050.0, 2_450.0],
            [380.0, 750.0, 2_300.0],
        ],
    );
    mouth(
        most,
        110.0,
        &[(a, 45.0, 1.0), (b, 60.0, 0.9), (c, 90.0, 0.5)],
        0.2,
    )
}

fn throat(t: f64, most: usize) -> Partials {
    let first = geo(3.0, 9.0, (PI * t).sin());
    let second = geo(24.0, 11.0, t);
    let third = geo(26.0, 70.0, t);
    turned(most, |k| {
        let level =
            0.5 / k + bump(k, first, 1.1) + 0.7 * bump(k, second, 1.4) + 0.4 * bump(k, third, 2.5);
        (level, 0.02 * k * k / 9.0)
    })
}

fn machine(t: f64, most: usize) -> Partials {
    let soft = mouth(
        most,
        130.8,
        &[
            (geo(280.0, 800.0, (PI * t).sin()), 50.0, 1.0),
            (geo(2_300.0, 800.0, t), 70.0, 0.9),
        ],
        0.4,
    );
    let wave = |x: f64| -> f64 {
        let each = soft.iter().take(48).enumerate().map(|(k, p)| {
            let a = TAU * x * (k + 1) as f64;
            f64::from(p[0]) * a.cos() + f64::from(p[1]) * a.sin()
        });
        each.sum()
    };
    // In a few levels, and never past two of them.
    let top = (0..256)
        .map(|k| wave(k as f64 / 256.0).abs())
        .fold(1e-9, f64::max);
    let steps: Vec<f64> = (0..most * 4)
        .map(|k| (wave(k as f64 / (most * 4) as f64) / top * 4.0).round() / 4.0)
        .collect();
    harmonics(most, |x| {
        steps[(x * steps.len() as f64) as usize % steps.len()].clamp(-0.6, 0.6)
    })
}

fn odd_to_even(t: f64, most: usize) -> Partials {
    let (odd, even) = ((0.5 * PI * t).cos(), (0.5 * PI * t).sin());
    sines(most, |k| {
        if k % 2.0 == 1.0 {
            odd / k
        } else {
            2.0 * even / k
        }
    })
}

fn primes(t: f64, most: usize) -> Partials {
    let last = geo(2.0, 113.0, t);
    let prime = |k: usize| k > 1 && (2..k).take_while(|d| d * d <= k).all(|d| k % d != 0);
    sines(most, |k| match k as usize {
        1 => 1.0,
        n if prime(n) => (1.0 + last - k).clamp(0.0, 1.0) / k.sqrt() * 0.9,
        _ => 0.0,
    })
}

fn ranks(t: f64, most: usize) -> Partials {
    let now = 1.0 + 8.0 * t;
    let each = [1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0];
    sines(most, |k| {
        let at = each.iter().position(|e| *e == k);
        at.map_or(0.0, |n| {
            (now - n as f64).clamp(0.0, 1.0) / (1.0 + 0.25 * n as f64)
        })
    })
}

fn bells(t: f64, most: usize) -> Partials {
    // A bell's partials to the nearest of a fundamental eight times lower.
    const EACH: [(f64, f64); 9] = [
        (8.0, 1.0),
        (16.0, 0.9),
        (19.0, 0.8),
        (24.0, 0.5),
        (32.0, 0.8),
        (43.0, 0.45),
        (53.0, 0.4),
        (66.0, 0.3),
        (91.0, 0.2),
    ];
    let low = (1.0 - 4.0 * t).max(0.0);
    let last = 1.0 + 8.0 * t;
    sines(most, |k| {
        let at = EACH.iter().enumerate().find(|(_, e)| e.0 == k);
        let one = if k == 1.0 { low + 0.25 } else { 0.0 };
        one + at.map_or(0.0, |(n, e)| e.1 * (last - n as f64).clamp(0.0, 1.0))
    })
}

fn glass(t: f64, most: usize) -> Partials {
    let at = [
        geo(5.0, 11.0, t),
        geo(17.0, 13.0, t),
        geo(29.0, 47.0, t),
        geo(71.0, 53.0, t),
    ];
    sines(most, |k| {
        let high: f64 = at
            .iter()
            .enumerate()
            .map(|(n, a)| bump(k, *a, 0.6) / (1.0 + n as f64))
            .sum();
        high + if k == 1.0 { 0.8 } else { 0.0 }
    })
}

fn growl(t: f64, most: usize) -> Partials {
    harmonics(most, |x| {
        let body = s(x) + 0.35 * t * s(2.0 * x);
        let teeth = (3.0 * t * s(x + 0.07) + 2.0 * t * s(3.0 * x)).sin();
        ((1.0 + 5.0 * t) * (body + 0.8 * t * teeth)).tanh()
    })
}

fn hollow(t: f64, most: usize) -> Partials {
    let (low, high) = (3.0, geo(4.0, 60.0, t));
    sines(most, |k| {
        let there = 1.0 / (1.0 + (k / low).powi(4)) + 1.0 / (1.0 + (high / k).powi(6));
        (k % 2.0) / k * there
    })
}

fn beating(t: f64, most: usize) -> Partials {
    // As two saws a little apart are at a moment, each harmonic further on
    // than the last.
    sines(most, |k| (0.5 * PI * k * t * 0.5).cos() / k)
}

fn knock(t: f64, most: usize) -> Partials {
    let at = geo(6.0, 40.0, t);
    sines(most, |k| {
        let low = if k < 5.0 { 1.0 / k } else { 0.0 };
        low + 0.9 * t.sqrt() * bump(k, at, 0.15 * at + 0.5)
    })
}

fn tar(t: f64, most: usize) -> Partials {
    let by = geo(0.4, 30.0, t);
    harmonics(most, |x| {
        let w = s(x) + 0.5 * s(2.0 * x + 0.15) + 0.25 * s(3.0 * x + 0.3);
        // Lopsided, as one valve is.
        (by * w + 0.3 * by.min(2.0)).tanh()
    })
}

fn scraped(t: f64, most: usize) -> Partials {
    harmonics(most, |x| {
        (TAU * x + 5.0 * t * s(7.0 * x) + 1.5 * s(x) * t).sin()
    })
}

fn bits(t: f64, most: usize) -> Partials {
    let levels = geo(64.0, 1.0, t).round();
    harmonics(most, |x| ((2.0 * x - 1.0) * levels).round() / levels)
}

fn crossed(t: f64, most: usize) -> Partials {
    let with = (t * 255.0).round() as u32;
    harmonics(most, |x| {
        let a = (x * 256.0) as u32;
        f64::from((a ^ ((a * 3) >> 2 & with)) & 255) / 127.5 - 1.0
    })
}

fn walsh(t: f64, most: usize) -> Partials {
    let n = 1 + (t * 15.0).round() as u32;
    // In order of how often they change sides: by the Gray code of their
    // number, its bits the other way about.
    let gray = n ^ (n >> 1);
    let mask = (0..5).fold(0, |m, b| m | (gray >> b & 1) << (4 - b));
    harmonics(most, |x| {
        let at = (x * 32.0) as u32;
        if (at & mask).count_ones() % 2 == 0 {
            1.0
        } else {
            -1.0
        }
    })
}

fn register(t: f64, most: usize) -> Partials {
    let long = 1usize << (3 + (t * 5.0).round() as usize);
    let n = (t * 11.0).round() as usize;
    let steps: Vec<f64> = (0..long).map(|k| chance(k, 11 + n % 3).signum()).collect();
    let mean = steps.iter().sum::<f64>() / long as f64;
    harmonics(most, |x| {
        steps[(x * long as f64) as usize % long] - mean + 0.35 * s(x)
    })
}

fn skipping(t: f64, most: usize) -> Partials {
    let by = 1.0 + 6.0 * t;
    harmonics(most, |x| {
        let held = (x * 16.0).floor() / 16.0;
        s(held * by) * (1.0 - 0.3 * t) + 0.3 * t * s(x)
    })
}

fn broken(t: f64, most: usize) -> Partials {
    let turn = (t * 15.0).round() as usize;
    harmonics(most, |x| {
        let piece = (x * 6.0) as usize;
        match (piece + turn * (1 + piece % 2)) % 6 {
            0 => s(x),
            1 => 2.0 * x - 1.0,
            2 => tri(3.0 * x),
            3 => s(5.0 * x).signum() * 0.8,
            4 => 1.0 - 2.0 * (4.0 * x).fract(),
            _ => s(9.0 * x) * x,
        }
    })
}

fn chirps(t: f64, most: usize) -> Partials {
    let by = 1.0 + 40.0 * t * t;
    harmonics(most, |x| s(x + by * x * x * 0.5) * (1.0 - x.powi(8)))
}

fn brass(t: f64, most: usize) -> Partials {
    // The harder it is blown the higher its harmonics reach (Risset).
    let top = geo(1.6, 22.0, t);
    sines(most, |k| {
        let falls = (1.0 + (k / top).powi(2)).powf(-1.3);
        falls * (0.4 + 0.6 * bump(k.ln(), 6f64.ln(), 1.0))
    })
}

fn reed(t: f64, most: usize) -> Partials {
    let shut = 0.5 - 0.42 * t;
    harmonics(most, |x| {
        let open = x / shut;
        match open < 1.0 {
            true => (PI * open).sin().powf(0.5 + t) * (1.0 + 0.3 * (TAU * 3.0 * open).sin() * t),
            false => 0.0,
        }
    })
}

fn bowed(t: f64, most: usize) -> Partials {
    let at = geo(0.04, 0.31, t);
    let box_of = |hz: f64| {
        let each = [
            (280.0, 50.0),
            (460.0, 60.0),
            (1_100.0, 250.0),
            (2_600.0, 700.0),
        ];
        0.35 + each.iter().map(|(f, w)| bump(hz, *f, *w)).sum::<f64>()
    };
    sines(most, |k| {
        (PI * k * at).sin().abs().max(0.05) / (k * at).min(1.0).max(0.2) / k * box_of(k * 196.0)
    })
}

fn struck(t: f64, most: usize) -> Partials {
    // A hammer an eighth of the way along, and what is left of it later.
    turned(most, |k| {
        let hit = (PI * k / 8.3).sin().abs() + 0.08;
        (
            hit / k.powf(0.7) * (-0.12 * t * k).exp(),
            0.0004 * k * k * k.min(20.0) * t,
        )
    })
}

fn pipes(t: f64, most: usize) -> Partials {
    let even = t.powf(0.7);
    sines(most, |k| {
        let falls = k.powf(-1.7 + 0.5 * t);
        if k % 2.0 == 1.0 {
            falls
        } else {
            even * falls
        }
    })
}

fn drift(t: f64, most: usize) -> Partials {
    turned(most, |k| {
        let n = k as usize;
        let quick = 0.5 + 1.5 * chance(n, 1).abs();
        let level = 0.5 + 0.5 * (TAU * (quick * t + chance(n, 2))).sin();
        (level * level / k, 0.2 * chance(n, 3))
    })
}

fn peaks(t: f64, most: usize) -> Partials {
    let frame = (t * 15.0).round() as usize;
    sines(most, |k| {
        let of = |n: usize| {
            let at = geo(1.5, 90.0, 0.5 + 0.5 * chance(frame, 20 + n));
            bump(k, at, 0.6 + 0.08 * at) * (0.7 + 0.3 * chance(frame, 40 + n))
        };
        0.4 / k + (0..5).map(of).sum::<f64>() / (1.0 + 0.04 * k)
    })
}

fn clouds(t: f64, most: usize) -> Partials {
    let falls = 2.2 - 1.9 * t;
    turned(most, |k| {
        let n = k as usize;
        (
            (0.4 + 0.6 * chance(n, 60).abs()) * k.powf(-falls),
            chance(n, 61),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_is_sound_and_has_a_name_of_its_own() {
        ready();
        let mut names = names();
        println!("{} tables", names.len());
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), LIST.len());
        let mut size = 0;
        for (n, t) in LIST.iter().enumerate() {
            let Some(bank) = bank(n) else {
                assert_eq!(n, OWN);
                continue;
            };
            if matches!(t.from, Origin::Made { .. }) {
                size += bank.size();
            }
            for f in 0..bank.frames() {
                let along = f as f32 / (bank.frames() - 1).max(1) as f32;
                let all: Vec<f32> = (0..2048)
                    .map(|k| bank.drawn(along, k as f32 / 2048.0))
                    .collect();
                let top = all.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                let mean = all.iter().sum::<f32>() / 2048.0;
                assert!(all.iter().all(|x| x.is_finite()));
                assert!((0.55..1.01).contains(&top), "{} {f}: {top}", t.name);
                assert!(mean.abs() < 0.05, "{} {f}: {mean}", t.name);
            }
        }
        println!("{:.1} MB", size as f64 / 1e6);
        assert!(size < 40_000_000);
    }

    /// One frame goes over into the next without cancelling on the way: that
    /// is where a table goes hollow half way between.
    #[test]
    fn nothing_goes_missing_between_two_frames() {
        ready();
        let mut worst = Vec::new();
        for (n, t) in LIST.iter().enumerate() {
            if !matches!(t.from, Origin::Made { .. }) {
                continue;
            }
            let bank = bank(n).expect("made");
            let level = |along: f32| {
                let all = (0..512).map(|k| bank.drawn(along, k as f32 / 512.0).powi(2));
                (all.sum::<f32>() / 512.0).sqrt()
            };
            let last = (bank.frames() - 1) as f32;
            for f in 0..bank.frames() - 1 {
                let [a, half, b] = [0.0, 0.5, 1.0].map(|p| level((f as f32 + p) / last));
                let lost = 20.0 * (half / a.min(b)).log10();
                worst.push((lost, t.name, f));
            }
        }
        worst.sort_by(|a, b| a.0.total_cmp(&b.0));
        for w in &worst[..12.min(worst.len())] {
            println!("{w:?}");
        }
        assert!(worst[0].0 > -8.0, "{:?}", worst[0]);
    }

    #[test]
    #[ignore = "writes a file"]
    fn draw_them_all() {
        ready();
        let mut out = String::new();
        for (n, t) in LIST.iter().enumerate() {
            let Some(bank) = bank(n) else { continue };
            for f in 0..bank.frames() {
                let along = f as f32 / (bank.frames() - 1).max(1) as f32;
                let wave = (0..256).map(|k| format!("{:.4}", bank.drawn(along, k as f32 / 256.0)));
                out += &format!("{}\t{f}\t{}\n", t.name, wave.collect::<Vec<_>>().join(","));
            }
        }
        std::fs::write(std::env::var("OUT").unwrap(), out).unwrap();
    }
}
