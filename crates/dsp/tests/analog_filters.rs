//! **The analog filters, measured**: each model against its circuit's
//! analysis, singing at its cutoff, kept finite whatever it is asked, and
//! how much it folds back when driven.
//!
//! The tables behind the numbers in the module docs print with
//!
//! ```text
//! cargo test -p applause-dsp --test analog_filters -- --nocapture --test-threads=1
//! ```

use applause_dsp_shared as _;

use applause_dsp::analog::filters::{Filter, MODELS, SINGERS};
use applause_dsp::analog::Quality;

const BLOCK: usize = 256;

fn made(model: usize, q: Quality, rate: f32) -> Filter {
    with_knobs(model, &[], q, rate)
}

fn with_knobs(model: usize, knobs: &[(usize, f32)], q: Quality, rate: f32) -> Filter {
    let mut f = Filter::new();
    f.set_model(model);
    f.prepare(rate, q);
    for &(k, v) in knobs {
        f.set_knob(k, v);
    }
    f
}

/// `x` through `f` in blocks, with the cutoff and resonance held.
fn through(f: &mut Filter, x: &[f32], fc: f32, res: f32, drive: f32) -> Vec<f32> {
    let mut out = x.to_vec();
    let cut = [fc; BLOCK];
    let r = [res; BLOCK];
    for chunk in out.chunks_mut(BLOCK) {
        let n = chunk.len();
        f.process(chunk, &cut[..n], &r[..n], drive);
    }
    out
}

fn sine(hz: f64, level: f32, rate: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            level * ((i as f64 * hz / f64::from(rate)).fract() * std::f64::consts::TAU).sin() as f32
        })
        .collect()
}

/// The level of `hz` in `y`, as a share of a sine of amplitude 1, over
/// whole periods at its end.
fn level_at(y: &[f32], hz: f64, rate: f32) -> f64 {
    let period = f64::from(rate) / hz;
    let periods = ((y.len() as f64 / 2.0) / period).floor().max(1.0);
    let n = (periods * period).round() as usize;
    let start = y.len() - n;
    let (mut c, mut s) = (0.0, 0.0);
    for (i, &v) in y[start..].iter().enumerate() {
        let ph = (start + i) as f64 * hz / f64::from(rate) * std::f64::consts::TAU;
        c += f64::from(v) * ph.cos();
        s += f64::from(v) * ph.sin();
    }
    2.0 * (c * c + s * s).sqrt() / n as f64
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// The small-signal gain at `hz`, in dB.
fn gain(model: usize, q: Quality, rate: f32, fc: f32, res: f32, hz: f64) -> f64 {
    gain_with(model, &[], q, rate, fc, res, hz)
}

fn gain_with(
    model: usize,
    knobs: &[(usize, f32)],
    q: Quality,
    rate: f32,
    fc: f32,
    res: f32,
    hz: f64,
) -> f64 {
    let mut f = with_knobs(model, knobs, q, rate);
    let n = (rate * 0.4) as usize;
    let x = sine(hz, 0.01, rate, n);
    let y = through(&mut f, &x, fc, res, 1.0);
    db(level_at(&y, hz, rate) / 0.01)
}

/// The pitch of `y`'s last half, from its rising zero crossings.
fn pitch(y: &[f32], rate: f32) -> Option<f64> {
    let half = &y[y.len() / 2..];
    let mean = half.iter().map(|&v| f64::from(v)).sum::<f64>() / half.len() as f64;
    let mut crossings = Vec::new();
    for i in 1..half.len() {
        let (a, b) = (f64::from(half[i - 1]) - mean, f64::from(half[i]) - mean);
        if a < 0.0 && b >= 0.0 {
            crossings.push(i as f64 - 1.0 + a / (a - b));
        }
    }
    if crossings.len() < 4 {
        return None;
    }
    let span = crossings[crossings.len() - 1] - crossings[0];
    Some(f64::from(rate) * (crossings.len() - 1) as f64 / span)
}

fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

fn name(m: usize) -> &'static str {
    MODELS[m].name
}

#[test]
#[ignore]
fn table_small_signal() {
    let rate = 48_000.0;
    for m in 0..MODELS.len() {
        for res in [0.0, 0.5, 0.9] {
            let f = made(m, Quality::Good, rate);
            print!("{:14} r{res:.1}", name(m));
            for hz in [100.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0] {
                let want = f.response(1000.0, res, hz as f32) as f64;
                let got: Vec<String> = Quality::ALL
                    .iter()
                    .map(|&q| format!("{:+.1}", gain(m, q, rate, 1000.0, res, hz) - want))
                    .collect();
                print!(" | {hz:5}: {want:6.1} [{}]", got.join(" "));
            }
            println!();
        }
    }
}

#[test]
#[ignore]
fn table_singing() {
    let rate = 48_000.0;
    for &m in SINGERS {
        for q in Quality::ALL {
            for res in [0.95, 1.0] {
                print!("{:14} {:?} {res}", name(m), q);
                for fc in [55.0, 220.0, 880.0, 1760.0, 3520.0] {
                    let mut f = made(m, q, rate);
                    let n = (rate * 4.0) as usize;
                    let y = through(&mut f, &vec![0.0; n], fc, res, 1.0);
                    let peak = y[n / 2..].iter().fold(0.0f32, |a, &v| a.max(v.abs()));
                    match pitch(&y, rate) {
                        Some(p) => print!(" | {fc}: {:+6.1}c {:.2}", cents(p, fc as f64), peak),
                        None => print!(" | {fc}: silent {peak:.1e}"),
                    }
                }
                println!();
            }
        }
    }
}

/// How far down what folds back is, in dB below what should be there.
///
/// The sine sits on a whole number of bins of an `N`-point transform, so
/// once the filter has settled every period of `N` samples is the same but
/// for the circuit's hiss; sixteen of them are averaged to put the hiss 12 dB
/// further down. Then everything at a multiple of the sine below half the
/// rate is wanted, everything at a multiple of it folded back is not, and
/// only what folds under 20 kHz is counted.
fn folded(model: usize, q: Quality, rate: f32, tone: f32, fc: f32, res: f32, drive: f32) -> f64 {
    const N: usize = 4096;
    const FRAMES: usize = 16;
    let bins = N as f64 / f64::from(rate);
    let m = ((f64::from(tone) * bins).round() as usize) | 1;
    let hz = m as f64 / bins;
    let mut f = made(model, q, rate);
    let settle = (rate * 0.25) as usize / N * N + N;
    let x = sine(hz, 1.0, rate, settle + FRAMES * N);
    let y = through(&mut f, &x, fc, res, drive);
    let mut re = vec![0.0f32; N];
    for frame in y[settle..].chunks(N) {
        for (r, &v) in re.iter_mut().zip(frame) {
            *r += v / FRAMES as f32;
        }
    }
    let mut im = vec![0.0f32; N];
    applause_dsp::fft::Fft::new(N).forward(&mut re, &mut im);
    let power = |b: usize| f64::from(re[b] * re[b] + im[b] * im[b]);
    let audible = (20_000.0 * bins) as usize;
    let (mut wanted, mut unwanted) = (0.0, 0.0);
    let mut seen = vec![false; N / 2 + 1];
    for n in 1..4000usize {
        let b = n * m % N;
        let b = b.min(N - b);
        if n * m <= N / 2 {
            wanted += power(b);
            seen[b] = true;
        } else if b <= audible && !seen[b] && !b.is_multiple_of(m) {
            unwanted += power(b);
            seen[b] = true;
        }
    }
    10.0 * (unwanted.max(1e-30) / wanted.max(1e-30)).log10()
}

/// The tones of a sweep across a keyboard, and the cutoffs it is heard
/// through: following the key at twice its pitch, and held at 1.5 kHz.
const SWEEP: [f32; 7] = [55.0, 130.0, 300.0, 700.0, 1500.0, 3000.0, 4200.0];

/// The worst of [`folded`] over [`SWEEP`] at `drive`.
fn worst_fold(model: usize, q: Quality, rate: f32, drive: f32) -> (f64, f32, f32) {
    let mut worst = (f64::MIN, 0.0, 0.0);
    for &t in &SWEEP {
        for fc in [2.0 * t, 1500.0] {
            let d = folded(model, q, rate, t, fc, 0.5, drive);
            if d > worst.0 {
                worst = (d, t, fc);
            }
        }
    }
    worst
}

#[test]
#[ignore]
fn table_folding() {
    for m in 1..MODELS.len() {
        for (q, rate) in [
            (Quality::Eco, 48_000.0),
            (Quality::Good, 48_000.0),
            (Quality::Good, 96_000.0),
            (Quality::Best, 48_000.0),
            (Quality::Best, 192_000.0),
        ] {
            print!("{:14} {:?} at {:3} kHz:", name(m), q, rate / 1000.0);
            for drive in [1.0, 4.0, 16.0] {
                let w = worst_fold(m, q, rate, drive);
                print!(
                    " | drive {drive:2}: {:6.1} dB ({} through {})",
                    w.0, w.1, w.2
                );
            }
            println!();
        }
    }
}

/// Every position of every switch a model has, and the middle of each knob
/// that is not one.
fn modes(model: usize) -> Vec<Vec<(usize, f32)>> {
    let mut out = vec![vec![]];
    for (k, knob) in MODELS[model].knobs.iter().enumerate() {
        if knob.steps.is_empty() {
            if knob.unit.is_empty() {
                out.push(vec![(k, 0.5 * (knob.min + knob.max))]);
            }
        } else {
            for step in 1..knob.steps.len() {
                out.push(vec![(k, step as f32)]);
            }
        }
    }
    out
}

/// The qualities at the rates the semi-modular gives them, and each at 48 kHz.
const PLAYED: [(Quality, f32); 5] = [
    (Quality::Eco, 48_000.0),
    (Quality::Good, 48_000.0),
    (Quality::Good, 96_000.0),
    (Quality::Best, 48_000.0),
    (Quality::Best, 192_000.0),
];

#[test]
fn played_quietly_each_quality_is_its_circuit_on_paper() {
    let mut worst = (0.0f64, String::new());
    for m in 0..MODELS.len() {
        for knobs in modes(m) {
            for (q, rate) in PLAYED {
                for (fc, res) in [(1000.0, 0.0), (2000.0, 0.6)] {
                    let f = with_knobs(m, &knobs, q, rate);
                    for hz in [150.0, 700.0, 1900.0, 3700.0] {
                        let want = f64::from(f.response(fc, res, hz as f32));
                        if want < -40.0 {
                            continue;
                        }
                        let got = gain_with(m, &knobs, q, rate, fc, res, hz);
                        // Eco at the given rate bends the top octaves as every
                        // filter solved there does.
                        let room = if q == Quality::Eco { 1.0 } else { 0.3 };
                        let miss = (got - want).abs();
                        assert!(
                            miss < room,
                            "{} {knobs:?} {q:?}@{rate}: {fc} Hz r{res} at {hz} Hz: {got:.2} dB, \
                             on paper {want:.2}",
                            name(m)
                        );
                        if miss > worst.0 {
                            worst = (miss, format!("{} {knobs:?} {q:?}@{rate} {hz}", name(m)));
                        }
                    }
                }
            }
        }
    }
    println!("furthest from paper: {:.2} dB, {}", worst.0, worst.1);
}

#[test]
fn those_that_can_sing_do_so_at_their_cutoff_over_five_octaves() {
    for &m in SINGERS {
        for (q, rate) in PLAYED {
            for octave in 0..=5 {
                let fc = 55.0 * 2f32.powi(octave);
                let mut f = made(m, q, rate);
                let n = (rate * 3.0) as usize;
                let y = through(&mut f, &vec![0.0; n], fc, 1.0, 1.0);
                let p = pitch(&y[n / 3..], rate)
                    .unwrap_or_else(|| panic!("{} {q:?}@{rate} at {fc} Hz is silent", name(m)));
                let off = cents(p, f64::from(fc));
                assert!(
                    off.abs() < 3.0,
                    "{} {q:?}@{rate} at {fc} Hz: {off:+.1} cents",
                    name(m)
                );
            }
        }
    }
}

/// The top of what a rate can hold leaves no room for what the curves add, so a
/// loop sings more softly there and sags less, and is raised by less.
#[test]
fn those_with_four_poles_are_still_in_tune_near_the_top() {
    for &m in SINGERS.iter().filter(|&&m| (1..=6).contains(&m)) {
        for (rate, fc, most) in [
            (48_000.0, 3_520.0, 6.0),
            (48_000.0, 7_040.0, 6.0),
            (96_000.0, 7_040.0, 6.0),
            (96_000.0, 14_080.0, 12.0),
        ] {
            let mut f = made(m, Quality::Good, rate);
            let y = through(&mut f, &vec![0.0; rate as usize], fc, 1.0, 1.0);
            let p = pitch(&y[y.len() / 2..], rate).expect("it sings");
            let off = cents(p, f64::from(fc));
            let what = format!("{} at {rate}, {fc} Hz: {off:+.1} cents", name(m));
            println!("{what}");
            assert!(off.abs() < most, "{what}");
        }
    }
}

#[test]
fn a_singer_starts_from_its_own_hiss_in_a_fraction_of_a_second() {
    for &m in SINGERS {
        let rate = 96_000.0;
        let mut f = made(m, Quality::Good, rate);
        let n = (rate * 2.0) as usize;
        let y = through(&mut f, &vec![0.0; n], 220.0, 1.0, 1.0);
        let full = y[n / 2..].iter().fold(0.0f32, |a, &v| a.max(v.abs()));
        assert!(full > 0.1, "{}: {full}", name(m));
        let half = y.iter().position(|v| v.abs() > 0.5 * full).unwrap();
        let ms = half as f32 / rate * 1000.0;
        println!("{:14} sings at {full:.2} after {ms:.0} ms", name(m));
        assert!(ms < 400.0, "{}: {ms} ms", name(m));
    }
}

#[test]
fn nothing_runs_away_whatever_it_is_asked_at_any_rate() {
    for rate in [
        44_100.0f32,
        48_000.0,
        88_200.0,
        96_000.0,
        176_400.0,
        192_000.0,
    ] {
        let n = (rate * 0.15) as usize;
        // A loud saw with noise on it, the cutoff swept over the whole range
        // three hundred times a second, the resonance swept and then full.
        let mut seed = 1u32;
        let x: Vec<f32> = (0..n)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                2.0 * (i as f32 * 97.0 / rate).fract() - 1.0 + (seed >> 9) as f32 / 8_388_608.0
                    - 1.0
            })
            .collect();
        let cut: Vec<f32> = (0..n)
            .map(|i| {
                20.0 * 1000f32
                    .powf(0.5 + 0.5 * (i as f32 * 300.0 / rate * std::f32::consts::TAU).sin())
            })
            .collect();
        let res: Vec<f32> = (0..n)
            .map(|i| {
                if i < n / 2 {
                    0.5 + 0.5 * (i as f32 * 450.0 / rate * std::f32::consts::TAU).sin()
                } else {
                    1.0
                }
            })
            .collect();
        for m in 0..MODELS.len() {
            for knobs in modes(m) {
                for q in Quality::ALL {
                    let mut f = with_knobs(m, &knobs, q, rate);
                    f.set_spread(m as u32, 1.0);
                    let mut io = x.clone();
                    for ((io, c), r) in io
                        .chunks_mut(BLOCK)
                        .zip(cut.chunks(BLOCK))
                        .zip(res.chunks(BLOCK))
                    {
                        f.process(io, c, r, 16.0);
                    }
                    let what = format!("{} {knobs:?} {q:?}@{rate}", name(m));
                    // The clean one never bends, so nothing holds it but its
                    // damping.
                    let most = if m == 0 { f32::MAX } else { 8.0 };
                    let bad = io.iter().position(|v| !(v.is_finite() && v.abs() <= most));
                    assert!(bad.is_none(), "{what}: {:?} at {bad:?}", bad.map(|i| io[i]));
                    // And with nothing played and no resonance it is quiet
                    // again: nothing inside has run away behind the rail.
                    let quiet =
                        through(&mut f, &vec![0.0; (rate * 0.4) as usize], 1000.0, 0.0, 1.0);
                    let end = &quiet[quiet.len() * 3 / 4..];
                    let rms = (end.iter().map(|v| v * v).sum::<f32>() / end.len() as f32).sqrt();
                    assert!(rms < 1e-2, "{what}: {rms} after");
                }
            }
        }
    }
}

#[test]
fn driven_four_times_over_it_folds_back_little() {
    // Good 60 dB down and Best 70, at 48 kHz and at the rate the semi-modular
    // gives each; `table_folding` prints them all.
    for m in 1..MODELS.len() {
        for (q, rate, floor) in [
            (Quality::Good, 48_000.0, 60.0),
            (Quality::Good, 96_000.0, 60.0),
            (Quality::Best, 48_000.0, 70.0),
            (Quality::Best, 192_000.0, 70.0),
        ] {
            let (d, tone, fc) = worst_fold(m, q, rate, 4.0);
            assert!(
                d < -floor,
                "{} {q:?}@{rate}: {d:.1} dB ({tone} Hz through {fc})",
                name(m)
            );
        }
    }
}

/// A curve that is driven this hard makes overtones far above any rate, and
/// only a mean over the way from one sample to the next takes them off.
#[test]
fn driven_sixteen_times_over_it_still_folds_back_less_than_it_plays() {
    for m in 1..MODELS.len() {
        for rate in [48_000.0, 96_000.0] {
            let (d, tone, fc) = worst_fold(m, Quality::Good, rate, 16.0);
            let what = format!("{} at {rate}: {d:.1} dB ({tone} Hz through {fc})", name(m));
            println!("{what}");
            assert!(d < -18.0, "{what}");
        }
    }
}

/// How far one sample of `level` in silence moves it.
fn moved_by(m: usize, rate: f32, level: f32) -> f32 {
    let mut x = vec![0.0; 4_000];
    x[2_000] = level;
    let y = through(&mut made(m, Quality::Good, rate), &x, 1_000.0, 0.2, 1.0);
    let rest = y[1_500..1_990].iter().fold(0.0f32, |a, v| a.max(v.abs()));
    y[1_990..].iter().fold(0.0f32, |a, v| a.max(v.abs())) - rest
}

/// A curve that is flat lets no more through for being pushed harder. A line
/// laid by the sample before does not know that yet, and oscillators that push
/// one another make spikes a sample long.
///
/// At a rate at which none of them raises it further: what raises it rings, and
/// a spike that rings is more than one.
#[test]
fn a_spike_charges_it_by_no_more_than_its_curves_let_through() {
    for m in 1..MODELS.len() {
        let (loud, louder) = (moved_by(m, 384_000.0, 20.0), moved_by(m, 384_000.0, 400.0));
        let what = format!("{}: {loud:.4}, then {louder:.4}", name(m));
        println!("{what}");
        assert!(louder < 1.5 * loud, "{what}");
    }
}

#[test]
fn spread_parts_differ_by_seed_and_not_by_chance() {
    let rate = 48_000.0;
    let sing = |seed: u32, amount: f32| {
        let mut f = made(1, Quality::Good, rate);
        f.set_spread(seed, amount);
        let n = (rate * 1.5) as usize;
        let y = through(&mut f, &vec![0.0; n], 440.0, 1.0, 1.0);
        (pitch(&y, rate).unwrap(), y)
    };
    let (a, ya) = sing(1, 1.0);
    let (b, _) = sing(2, 1.0);
    let (a2, ya2) = sing(1, 1.0);
    assert_eq!(ya, ya2, "the same seed is the same unit");
    assert_eq!(a, a2);
    let apart = cents(a, b).abs();
    assert!(apart > 1.0 && apart < 150.0, "{apart} cents");
    let (c, _) = sing(1, 0.0);
    assert!(cents(c, 440.0).abs() < 3.0, "a textbook unit is in tune");
}

#[test]
fn the_pole_mixer_makes_its_fifteen() {
    use applause_dsp::analog::filters::POLE_MODES;
    let mut f = made(6, Quality::Good, 48_000.0);
    let at = |f: &Filter, hz: f32| f.response(1000.0, 0.0, hz);
    for (i, mode) in POLE_MODES.iter().enumerate() {
        f.set_knob(0, i as f32);
        let (low, mid, high) = (at(&f, 30.0), at(&f, 1000.0), at(&f, 15_000.0));
        assert!(
            low.is_finite() && mid.is_finite() && high.is_finite(),
            "{mode}"
        );
        match *mode {
            "LP4" => assert!(low > -0.5 && high < -60.0),
            "HP3" => assert!(low < -60.0 && high > -0.5),
            "N2" => assert!(mid < -40.0 && low > -0.5 && high > -0.5),
            "PH3" => assert!(low.abs() < 0.1 && mid.abs() < 0.1 && high.abs() < 0.1),
            "BP2" => assert!(mid > -0.5 && low < -20.0 && high < -15.0),
            _ => {}
        }
    }
}

#[test]
fn the_low_pass_gate_plucks_and_dies_away_slowly() {
    let rate = 48_000.0;
    let mut f = made(12, Quality::Good, rate);
    let n = (rate * 1.0) as usize;
    let x = sine(440.0, 0.5, rate, n);
    // A five-millisecond pulse of light, then dark.
    let cut: Vec<f32> = (0..n)
        .map(|i| if i < 240 { 20_000.0 } else { 5.0 })
        .collect();
    let mut io = x.clone();
    for ((io, c), r) in io
        .chunks_mut(BLOCK)
        .zip(cut.chunks(BLOCK))
        .zip([[0.0f32; BLOCK]].iter().cycle())
    {
        let len = io.len();
        f.process(io, c, &r[..len], 1.0);
    }
    let level = |from: f32, to: f32| {
        let s = &io[(from * rate) as usize..(to * rate) as usize];
        db((s.iter().map(|v| f64::from(v * v)).sum::<f64>() / s.len() as f64).sqrt())
    };
    let at = |t: f32| level(t, t + 0.01);
    let (start, early, mid, late) = (at(0.005), at(0.05), at(0.2), at(0.6));
    println!("pluck: {start:.1} dB, {early:.1} at 50 ms, {mid:.1} at 200 ms, {late:.1} at 600 ms");
    assert!(start > -15.0, "it opens: {start}");
    assert!(early < start - 15.0, "it falls fast at first: {early}");
    // The first 50 ms take more away than each 100 ms after 200 do.
    let (fast, slow) = (start - early, (mid - late) / 4.0);
    assert!(
        fast > 2.0 * slow,
        "and then slowly: {fast:.1} against {slow:.1} dB"
    );
    assert!(late > -150.0, "with a tail: {late}");
}

/// The first `n` harmonics of `hz` in `y`, in dB of a full-scale sine.
fn harmonics(y: &[f32], hz: f64, rate: f32, n: usize) -> Vec<f64> {
    (1..=n)
        .map(|h| db(level_at(y, hz * h as f64, rate)))
        .collect()
}

#[test]
#[ignore]
fn table_driven() {
    // A sine of 220 Hz through 1.5 kHz at resonance 0.5: the level, how much
    // of it is harmonics, and how far Eco and Good are from Best in each of
    // the first ten harmonics that are within 60 dB of the first.
    let rate = 48_000.0;
    let hz = 220.0;
    for m in 1..MODELS.len() {
        for drive in [1.0, 4.0] {
            let runs: Vec<Vec<f64>> = [
                (Quality::Eco, 48_000.0),
                (Quality::Good, 96_000.0),
                (Quality::Best, 192_000.0),
            ]
            .iter()
            .map(|&(q, r)| {
                let mut f = made(m, q, r);
                let n = (r * 0.5) as usize;
                let y = through(&mut f, &sine(hz, 1.0, r, n), 1500.0, 0.5, drive);
                harmonics(&y, hz, r, 10)
            })
            .collect();
            let thd = |h: &[f64]| {
                let p: f64 = h[1..].iter().map(|d| 10f64.powf(d / 10.0)).sum();
                10.0 * (p / 10f64.powf(h[0] / 10.0)).log10()
            };
            let apart = |a: &[f64], b: &[f64]| {
                a.iter()
                    .zip(b)
                    .filter(|(_, &b)| b > runs[2][0] - 60.0)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f64, f64::max)
            };
            println!(
                "{:14} drive {drive}: first {:6.1} dB, THD {:6.1} / {:6.1} / {:6.1} dB (Eco/Good/Best), \
                 harmonics apart from Best: Eco {:4.1} dB, Good {:4.1} dB",
                name(m),
                runs[2][0],
                thd(&runs[0]),
                thd(&runs[1]),
                thd(&runs[2]),
                apart(&runs[0], &runs[2]),
                apart(&runs[1], &runs[2]),
            );
            let _ = rate;
        }
    }
}
