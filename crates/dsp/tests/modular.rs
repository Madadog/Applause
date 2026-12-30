//! **The semi-modular measured against what it is after**: its tuning, its
//! envelopes' times, its glide, how loud its sounds are next to each other, and
//! what it costs.
//!
//! The table of costs is ignored by default and means nothing unoptimised:
//!
//! ```text
//! CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp \
//!     --test modular -- --ignored --nocapture --test-threads=1
//! ```

use applause_dsp_shared as _;

#[path = "measure/clock.rs"]
mod clock;

use applause_dsp::modular::jacks::{inp, out};
use applause_dsp::modular::params as p;
use applause_dsp::modular::{presets, Modular};
use applause_plugin::{NoteEvent, Plugin};

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;
/// A sample's time, in nanoseconds.
const BUDGET: f64 = 1e9 / SR as f64;

fn on(pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 0.8,
        channel: 0,
    }
}

fn off(pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame: 0, pitch, channel: 0 }
}

fn made(sets: &[(u32, f32)]) -> Modular {
    drawn(1, sets)
}

/// One that draws the chances of `seed`, and so the same ones whichever
/// tests ran before this one and beside it. [`Modular::new`] gives every copy
/// in the program its own, and a pad of drifting oscillators is up to 4 dB
/// louder in one copy than in another where it is loudest: measured on
/// whichever copy came, a bound was kept or not by what else was running.
fn drawn(seed: u32, sets: &[(u32, f32)]) -> Modular {
    let mut m = Modular::with_chances(seed);
    m.load(sets);
    m.prepare(SR, BLOCK);
    m
}

/// `blocks` blocks, with `events(block)` at the start of each: the left and the
/// right added.
fn play(m: &mut Modular, blocks: usize, events: &dyn Fn(usize) -> Vec<NoteEvent>) -> Vec<f32> {
    let mut all = Vec::with_capacity(blocks * BLOCK);
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    for b in 0..blocks {
        m.process(&mut l, &mut r, &events(b));
        all.extend(l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)));
    }
    all
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// The frequency of what is played, from where it crosses zero going up,
/// between the first and the last crossing.
fn frequency(x: &[f32]) -> f32 {
    let ups: Vec<f64> = x
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0)
        .map(|(k, w)| k as f64 + (w[0] / (w[0] - w[1])) as f64)
        .collect();
    let n = ups.len() - 1;
    (n as f64 * SR as f64 / (ups[n] - ups[0])) as f32
}

/// A plain patch to measure with: one sine, the filter open, nothing moving.
fn plain() -> Vec<(u32, f32)> {
    vec![
        (p::ANALOG, 0.0),
        (p::vco(0, p::MODEL), 5.0),
        (p::vco(0, p::WAVE), 3.0),
        (p::MIX + 1, 0.0),
        (p::CUTOFF, 20_000.0),
        (p::FILTER_ENV, 0.0),
        (p::FILTER_KEY, 0.0),
        (p::VCA_VELOCITY, 0.0),
        (p::VIBRATO, 0.0),
        (p::VOICES, 1.0),
        (p::ENV2 + 2, 1.0),
    ]
}

#[test]
fn an_a_is_440_hz_in_every_model_with_nothing_analog() {
    for model in 0..applause_dsp::analog::osc::MODELS.len() {
        let mut sets = plain();
        sets.push((p::vco(0, p::MODEL), model as f32));
        sets.push((p::vco(0, p::WAVE), 0.0));
        sets.push((p::CUTOFF, 1500.0));
        let mut m = made(&sets);
        let y = play(&mut m, 80, &|b| if b == 0 { vec![on(69)] } else { vec![] });
        let hz = frequency(&y[9600..]);
        let cents = 1200.0 * (hz / 440.0).log2();
        assert!(
            cents.abs() < 3.0,
            "model {model}: {hz} Hz, {cents:.1} cents"
        );
    }
}

/// Where the level first passes `share` of its top, in seconds after `from`.
fn when(env: &[f32], from: usize, share: f32) -> f32 {
    let top = env[from..].iter().cloned().fold(0.0, f32::max);
    let k = env[from..].iter().position(|&v| v >= share * top).unwrap();
    k as f32 / SR
}

/// How loud it is, smoothed over a millisecond.
fn envelope(y: &[f32]) -> Vec<f32> {
    let mut level = 0.0;
    let k = 1.0 - (-1.0 / (0.001 * SR)).exp();
    y.iter()
        .map(|v| {
            level += k * (v.abs() - level);
            level
        })
        .collect()
}

#[test]
fn an_attack_takes_as_long_as_it_says_and_a_release_falls_as_an_rc_does() {
    for attack in [0.01, 0.1, 0.5] {
        let mut sets = plain();
        sets.extend([
            (p::ENV2, attack),
            (p::ENV2 + 1, 1.0),
            (p::ENV2 + 3, 0.3),
            (p::VCA_MODE, 0.0),
        ]);
        let mut m = made(&sets);
        let y = play(&mut m, 300, &|b| match b {
            0 => vec![on(69)],
            150 => vec![off(69)],
            _ => vec![],
        });
        let e = envelope(&y);
        // The top is reached on time: the RC aims past it, so it is nearly
        // straight on the way.
        let t = when(&e, 0, 0.97);
        assert!((t - attack).abs() < 0.1 * attack + 0.003, "{attack}: {t}");
        // Half way up a little before half the time, as an RC aimed past the
        // top is.
        let half = when(&e, 0, 0.5);
        assert!(
            half > 0.3 * attack && half < 0.5 * attack + 0.002,
            "{attack}: {half}"
        );
        // The release: a third of the set time is one time constant, so it is
        // down by 1/e there.
        let at = 150 * BLOCK;
        let start = e[at];
        let k = e[at..]
            .iter()
            .position(|&v| v < start / std::f32::consts::E)
            .unwrap();
        let tau = k as f32 / SR;
        assert!((tau - 0.1).abs() < 0.012, "{attack}: release tau {tau}");
    }
}

#[test]
fn a_glide_takes_its_time_whatever_the_interval() {
    // A linear glide is the same time over an octave and over two; an RC one
    // is a time constant, so it is the same share of the way in the same time.
    for (kind, interval) in [(1.0, 12), (1.0, 24), (0.0, 12), (0.0, 24)] {
        let mut sets = plain();
        sets.extend([(p::GLIDE, 0.2), (p::GLIDE_KIND, kind), (p::LEGATO, 1.0)]);
        let mut m = made(&sets);
        play(&mut m, 10, &|b| if b == 0 { vec![on(45)] } else { vec![] });
        let to = 45 + interval;
        let y = play(&mut m, 60, &|b| if b == 0 { vec![on(to)] } else { vec![] });
        // Where it is when 0.1 s have gone: half way, or 1 - 1/e^(0.1/τ).
        let window = &y[4800 - 1200..4800 + 1200];
        let hz = frequency(window);
        let gone = (hz / 110.0).log2() * 12.0 / interval as f32;
        let want = if kind > 0.5 {
            0.5
        } else {
            1.0 - (-0.1f32 / (0.2 / 3.0)).exp()
        };
        assert!(
            (gone - want).abs() < 0.08,
            "{kind} {interval}: {gone} of the way, not {want}"
        );
    }
}

#[test]
fn a_cable_from_the_lfo_to_the_pitch_vibrates_it_by_as_much_as_it_says() {
    // An octave of square LFO into VCO 1's pitch, on top of the keys: the
    // note jumps an octave and back.
    let mut sets = plain();
    sets.extend([
        (p::LFO1, 2.0),
        (p::LFO1 + 1, 4.0),
        (p::cable_from(0), out::PITCH as f32),
        (p::cable_to(0), inp::VCO1 as f32),
        (p::cable_from(1), out::LFO1 as f32),
        (p::cable_to(1), inp::VCO1 as f32),
        (p::cable_amount(1), 0.5),
    ]);
    let mut m = made(&sets);
    let y = play(&mut m, 200, &|b| if b == 0 { vec![on(57)] } else { vec![] });
    let mut seen: Vec<f32> = y[4800..]
        .as_chunks::<4800>()
        .0
        .iter()
        .map(|c| frequency(&c[600..4200]))
        .collect();
    seen.sort_by(f32::total_cmp);
    let (low, high) = (seen[0], seen[seen.len() - 1]);
    // ±0.5 of a unit is ±half an octave.
    let span = (high / low).log2();
    assert!((span - 1.0).abs() < 0.05, "{low} to {high}");
}

/// How loud a preset is: its loudest tenth of a second of a chord a little
/// under the middle held for two seconds and let go. A tenth, so that a drum
/// is as loud as a pad where it is loudest, which is what is heard.
///
/// Of four copies, each with its own chances, and what they come to between
/// them: the oscillators of a pad drift apart and beat, so one copy's loudest
/// tenth is up to 4 dB over another's (Warm Pad, Transistor Rain).
fn loudness(sets: &[(u32, f32)]) -> f32 {
    let copies = [1u32, 0x9E37_79BA, 0x3C6E_F373, 0xDAA6_6D2C];
    let each = copies.map(|seed| {
        let mut m = drawn(seed, sets);
        let y = play(&mut m, 500, &|b| match b {
            0 => vec![on(48), on(55), on(60)],
            380 => vec![off(48), off(55), off(60)],
            _ => vec![],
        });
        y.chunks(4_800).map(rms).fold(0.0, f32::max)
    });
    // The middle of them in decibels.
    each.iter().product::<f32>().powf(0.25)
}

#[test]
fn every_sound_is_about_as_loud_as_the_others() {
    let all = presets::all();
    let levels: Vec<f32> = all.iter().map(|p| db(loudness(&p.sets))).collect();
    let mut sorted = levels.clone();
    sorted.sort_by(f32::total_cmp);
    let middle = sorted[sorted.len() / 2];
    let mut wrong = Vec::new();
    for (p, l) in all.iter().zip(&levels) {
        let level = p.sets.iter().find(|s| s.0 == p::LEVEL).map_or(0.4, |s| s.1);
        let fair = level * 10f32.powf((-18.0 - l) / 40.0);
        println!(
            "{:24} {:6.1} dB, level {level:.2} would be {fair:.2}",
            p.name, l
        );
        if (l - middle).abs() > 4.0 {
            wrong.push(format!("{} {:+.1}", p.name, l - middle));
        }
    }
    let plain = db(loudness(&[]));
    println!(
        "{:24} {plain:6.1} dB, the middle {middle:.1}",
        "as it starts"
    );
    if (plain - middle).abs() > 4.0 {
        wrong.push(format!("as it starts {:+.1}", plain - middle));
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    // Not too quiet to be heard and not over the top.
    assert!((-24.0..-8.0).contains(&middle), "{middle}");
}

// ---------------------------------------------------------------------------
// What it costs
// ---------------------------------------------------------------------------

const CHORD: [u8; 8] = [48, 52, 55, 59, 62, 65, 69, 72];

/// Nanoseconds a sample over `blocks` blocks with a chord of `voices` notes
/// struck at the start: the best of `tries`, in the time this thread was
/// given, and as many times less as the machine was slow while it was
/// measured (`measure/clock.rs`).
fn cost(sets: &[(u32, f32)], voices: usize, blocks: usize, tries: usize) -> f64 {
    let mut pace = clock::Pace::new();
    let best = (0..tries)
        .map(|_| {
            pace.look();
            let mut m = made(sets);
            let notes: Vec<NoteEvent> = CHORD[..voices].iter().map(|&k| on(k)).collect();
            let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
            m.process(&mut l, &mut r, &notes);
            let t = clock::now();
            for _ in 0..blocks {
                m.process(&mut l, &mut r, &[]);
                std::hint::black_box((&l, &r));
            }
            t.elapsed().as_nanos() as f64 / (blocks * BLOCK) as f64
        })
        .fold(f64::INFINITY, f64::min);
    best / pace.slow()
}

/// Eight voices at Good in a small part of the time they take to play, and
/// nothing played next to nothing. The limits are 1.7 times what was measured
/// on the machine this was written on (8.7 % and 20.6 % of real time, and 33
/// ns a sample for nothing), so that twice as slow is over them; a slow
/// afternoon is not, for [`cost`] is in the thread's own time and against the
/// pace of the machine as it was measured.
#[test]
fn it_keeps_up_and_it_rests() {
    let chord = cost(&[], 8, 40, 2);
    println!("{:.1} % of real time", 100.0 * chord / BUDGET);
    assert!(chord < 0.15 * BUDGET, "{chord:.0} ns of {BUDGET:.0}");
    // The dearest oscillator twice over, the second synced to the first,
    // both folded: their folders run at twice the rate at Good.
    let complex = cost(
        &[
            (p::vco(0, p::MODEL), 6.0),
            (p::vco(1, p::MODEL), 6.0),
            (p::vco(1, p::SYNC), 1.0),
            (p::vco(0, p::OSC_KNOBS + 2), 0.4),
            (p::vco(1, p::OSC_KNOBS + 2), 0.4),
        ],
        8,
        40,
        2,
    );
    println!(
        "{:.1} % with two complex oscillators",
        100.0 * complex / BUDGET
    );
    assert!(complex < 0.35 * BUDGET, "{complex:.0} ns of {BUDGET:.0}");
    let idle = cost(&[], 0, 400, 2);
    println!("{idle:.1} ns for nothing");
    assert!(idle < 56.0, "{idle:.1} ns for nothing");
}

#[test]
#[ignore]
fn table_of_costs() {
    let with = |extra: &[(u32, f32)]| {
        let mut s = vec![];
        s.extend_from_slice(extra);
        s
    };
    println!("ns a sample, and % of a core at 48 kHz");
    for (q, name) in ["Eco", "Good", "Best"].iter().enumerate() {
        let sets = with(&[(p::QUALITY, q as f32)]);
        let one = cost(&sets, 1, 200, 5);
        let eight = cost(&sets, 8, 200, 5);
        let mut feedback = sets.clone();
        // Something after the filter into the oscillators: a sample at a time.
        feedback.extend([
            (p::cable_from(0), out::FILTER as f32),
            (p::cable_to(0), (inp::VCO1 + 1) as f32),
        ]);
        let fed = cost(&feedback, 8, 200, 5);
        let mut busy = sets.clone();
        busy.extend([
            (p::vco(0, p::MODEL), 6.0),
            (p::vco(1, p::SYNC), 1.0),
            (p::MIX + 3, 0.3),
            (p::MIX + 4, 0.3),
            (p::FOLD, 0.4),
        ]);
        let all = cost(&busy, 8, 200, 5);
        let pc = |ns: f64| 100.0 * ns / BUDGET;
        println!(
            "{name:5} 1 voice {one:6.0} ({:4.1} %)  8 voices {eight:6.0} ({:4.1} %)  \
             fed back {fed:6.0} ({:4.1} %)  everything {all:6.0} ({:4.1} %)",
            pc(one),
            pc(eight),
            pc(fed),
            pc(all)
        );
    }
    let idle = cost(&[], 0, 2000, 5);
    println!("nothing played: {idle:.2} ns a sample");
    println!("8 voices at Good through each filter:");
    for (k, m) in applause_dsp::analog::filters::MODELS.iter().enumerate() {
        let ns = cost(&[(p::FILTER_MODEL, k as f32)], 8, 200, 3);
        println!(
            "{:24} {:6.0} ns ({:4.1} %)",
            m.name,
            ns,
            100.0 * ns / BUDGET
        );
    }
    println!("8 voices at Good through each effect, and nothing played once it has rested:");
    for (k, e) in applause_dsp::analog::fx::MODELS.iter().enumerate().skip(1) {
        let sets = [(p::fx(0, p::FX_MODEL), k as f32)];
        let ns = cost(&sets, 8, 200, 3);
        let mut m = made(&sets);
        let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
        for _ in 0..3000 {
            m.process(&mut l, &mut r, &[]);
        }
        let t = clock::now();
        for _ in 0..2000 {
            m.process(&mut l, &mut r, &[]);
            std::hint::black_box((&l, &r));
        }
        let rest = t.elapsed().as_nanos() as f64 / (2000 * BLOCK) as f64;
        println!(
            "{:24} {:6.0} ns ({:4.1} %)  resting {rest:5.1} ns",
            e.name,
            ns,
            100.0 * ns / BUDGET
        );
    }
    for preset in presets::all() {
        let ns = cost(&preset.sets, 8, 100, 3);
        println!(
            "{:24} {:6.0} ns ({:4.1} %)",
            preset.name,
            ns,
            100.0 * ns / BUDGET
        );
    }
}

/// Eight voices at Good for a second, for a profiler to watch.
#[test]
#[ignore]
fn a_chord_for_a_profiler() {
    let ns = cost(&[], 8, 188, 1);
    println!("{ns:.0} ns a sample");
}

/// How loud the plain patch is through each filter: quietly and resonant,
/// and driven, next to the plain one. To read, not to pass.
#[test]
#[ignore]
fn table_of_filter_levels() {
    use applause_dsp::analog::filters::MODELS;
    for res in [0.0, 0.2, 0.8] {
        for drive in [0.0, 1.0] {
            let base = |model: usize| {
                let sets = [
                    (p::FILTER_MODEL, model as f32),
                    (p::RESONANCE, res),
                    (p::FILTER_DRIVE, drive),
                    (p::FILTER_ENV, 0.0),
                    (p::CUTOFF, 800.0),
                ];
                db(loudness(&sets))
            };
            let clean = base(0);
            print!("resonance {res} drive {drive}: Clean {clean:.1} dB;");
            for (k, m) in MODELS.iter().enumerate().skip(1) {
                print!(" {} {:+.1}", m.name, base(k) - clean);
            }
            println!();
        }
    }
}
