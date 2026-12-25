//! How long things take, because a panel asks again on every movement of a
//! knob, and how much the library costs to have at all.
//!
//! The limits are generous: they are there to catch something becoming ten
//! times slower, in any build, on a busy machine. For the numbers themselves:
//!
//! ```sh
//! CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-music --test speed -- --nocapture
//! ```

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use applause_music::grooves::{self, grid};
use applause_music::harmony::{progression, Backing};
use applause_music::param::Params;
use applause_music::section::{self, SectionParams};
use applause_music::{bass, catalogue, comp, Key, Mode, PitchClass};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

/// The system's allocator, keeping count of what is held.
struct Counting;

static HELD: AtomicI64 = AtomicI64::new(0);

// SAFETY: every call is passed on unchanged; only a number is kept beside it.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        HELD.fetch_add(l.size() as i64, Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        HELD.fetch_sub(l.size() as i64, Ordering::Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// The middle one of several runs.
fn time<T>(runs: usize, mut f: impl FnMut() -> T) -> Duration {
    let mut all: Vec<Duration> = (0..runs)
        .map(|_| {
            let t = clock::now();
            std::hint::black_box(f());
            t.elapsed()
        })
        .collect();
    all.sort_unstable();
    all[runs / 2]
}

/// Says how the slowest and the typical of a list did, and gives the slowest.
fn report(what: &str, mut each: Vec<(Duration, String)>) -> Duration {
    each.sort_unstable();
    let total: Duration = each.iter().map(|e| e.0).sum();
    let worst = each.last().unwrap();
    println!(
        "{what}: {} of them, mean {:?}, slowest {:?} ({})",
        each.len(),
        total / each.len() as u32,
        worst.0,
        worst.1
    );
    worst.0
}

// One test, so that nothing else allocates or competes while it counts.
#[test]
fn nothing_here_is_slow_enough_to_be_felt() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/grooves/data");
    let files: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    let text: usize = files.iter().map(String::len).sum();
    println!("library text: {text} bytes in the binary");
    let parse = time(9, || {
        files
            .iter()
            .map(|f| grid::parse("x", f).unwrap().len())
            .sum::<usize>()
    });
    println!("parse every file: {parse:?}");

    let before = HELD.load(Ordering::Relaxed);
    let t = clock::now();
    let library = grooves::library();
    println!("first library(): {:?}", t.elapsed());
    let held = HELD.load(Ordering::Relaxed) - before;
    println!(
        "library held: {} KiB for {} grooves",
        held / 1024,
        library.len()
    );

    let key = Key::new(PitchClass(0), Mode::Major);
    let chords = progression("pop").unwrap().over(key, (4, 4), 16);
    let backing = Backing::new(key, (4, 4), 16).with_chords(chords);
    let busy = Params::of(&[
        ("density", 0.6),
        ("humanise", 0.5),
        ("ghosts", 0.5),
        ("kick", 0.5),
    ]);
    let mut worst = Duration::ZERO;
    for (how, params) in [("at rest", Params::new()), ("turned up", busy)] {
        let drums = library
            .iter()
            .map(|g| (time(5, || g.arrange(16, &params)), g.id.clone()));
        worst = worst.max(report(&format!("16 bars of drums, {how}"), drums.collect()));
        for (what, list) in [("bass", bass::presets()), ("comp", comp::presets())] {
            let each = list
                .iter()
                .map(|p| (time(5, || p.play(&backing, &params)), p.id.into()));
            worst = worst.max(report(&format!("16 bars of {what}, {how}"), each.collect()));
        }
    }
    let each = section::sections().iter().map(|s| {
        let backing = s.backing(key, 16);
        let run = time(5, || s.play(&backing, &SectionParams::default()));
        (run, s.id.into())
    });
    worst = worst.max(report("16 bars of a whole section", each.collect()));

    let t = clock::now();
    let entries = catalogue::entries().len();
    println!(
        "first catalogue::entries(): {:?}, {entries} of them",
        t.elapsed()
    );
    let words = [
        "",
        "swing",
        "two beat",
        "jazz walking quarters",
        "nothing like this",
    ];
    let each = words.map(|w| (time(21, || catalogue::search(None, w)), format!("{w:?}")));
    let search = report("searches", each.to_vec());

    assert!(
        search < Duration::from_millis(20),
        "searching took {search:?}"
    );
    assert!(parse < Duration::from_millis(500), "parsing took {parse:?}");
    assert!(worst < Duration::from_millis(100), "16 bars took {worst:?}");
}
