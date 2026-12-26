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

mod formulas;

use std::f64::consts::{PI, TAU};
use std::sync::LazyLock;

use crate::parts::bank::{harmonics, Bank, Loud, Partials};
use crate::parts::tables as shared;
use formulas::*;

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
