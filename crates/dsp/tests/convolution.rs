//! **The convolution is a convolution**: what comes out is what the definition
//! says, at once, whatever the length of the response and the size of the
//! blocks.

use applause_dsp_shared as _;

use std::sync::Arc;

use applause_dsp::effects::convolution::engine::{Convolver, Ir, Parcel};
use applause_plugin::Inbox;

/// The same noise every time.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }

    fn take(&mut self, n: usize) -> Vec<f32> {
        (0..n).map(|_| self.next()).collect()
    }

    fn below(&mut self, n: usize) -> usize {
        ((self.next() * 0.5 + 0.5) * n as f32) as usize % n
    }
}

/// The definition.
fn direct(x: &[f32], h: &[f32]) -> Vec<f64> {
    let mut y = vec![0.0f64; x.len()];
    for (k, h) in h.iter().enumerate().filter(|(_, h)| **h != 0.0) {
        for (y, x) in y[k.min(x.len())..].iter_mut().zip(x) {
            *y += f64::from(*x) * f64::from(*h);
        }
    }
    y
}

fn give(c: &mut Convolver, inbox: &Inbox<Parcel>, sides: &[&[f32]]) {
    inbox.put(Box::new(Parcel::new(Arc::new(Ir::new(sides)))));
    c.receive(inbox);
}

/// Run `x` through it in blocks of what `size` says.
fn run(c: &mut Convolver, x: [&[f32]; 2], mut size: impl FnMut() -> usize) -> [Vec<f32>; 2] {
    let n = x[0].len();
    let mut out = [vec![0.0; n], vec![0.0; n]];
    let mut late = [vec![0.0; 512], vec![0.0; 512]];
    let mut at = 0;
    while at < n {
        let m = size().clamp(1, 512).min(n - at);
        let [l, r] = &mut out;
        let [a, b] = &mut late;
        c.run(
            x.map(|x| &x[at..at + m]),
            [&mut l[at..at + m], &mut r[at..at + m]],
            [&mut a[..m], &mut b[..m]],
        );
        for i in 0..m {
            l[at + i] += a[i];
            r[at + i] += b[i];
        }
        at += m;
    }
    out
}

/// How far `got` is from `want`, against how loud that is.
fn off(got: &[f32], want: &[f64]) -> f64 {
    let power: f64 = want.iter().map(|y| y * y).sum();
    let wrong: f64 = got
        .iter()
        .zip(want)
        .map(|(a, b)| (f64::from(*a) - b).powi(2))
        .sum();
    (wrong / power.max(1e-30)).sqrt()
}

#[test]
fn it_is_what_the_definition_says_for_any_length_and_any_blocks() {
    let mut noise = Noise(7);
    let mut lengths = vec![
        1, 2, 127, 128, 129, 2_047, 2_048, 2_049, 8_191, 8_193, 30_000,
    ];
    lengths.extend((0..8).map(|_| 1 + noise.below(40_000)));
    for (turn, length) in lengths.into_iter().enumerate() {
        let sides: Vec<Vec<f32>> = (0..if turn % 2 == 0 { 4 } else { 2 })
            .map(|_| noise.take(length))
            .collect();
        let sides: Vec<&[f32]> = sides.iter().map(|s| &s[..]).collect();
        let x = [noise.take(26_000), noise.take(26_000)];
        let mut c = Convolver::new(60_000);
        let inbox = Inbox::new();
        give(&mut c, &inbox, &sides);
        let fixed = [1, 17, 64, 128, 441, 512][turn % 6];
        let mut sizes = Noise(turn as u32 + 1);
        let got = run(&mut c, [&x[0], &x[1]], || match turn % 3 {
            0 => 1 + sizes.below(512),
            _ => fixed,
        });
        let own = |s: usize| match sides.len() {
            4 => {
                let (a, b) = (direct(&x[0], sides[s]), direct(&x[1], sides[2 + s]));
                a.iter().zip(&b).map(|(a, b)| a + b).collect()
            }
            _ => direct(&x[s], sides[s]),
        };
        for s in 0..2 {
            let off = off(&got[s], &own(s));
            println!("{length} long, side {s}: {off:.2e}");
            assert!(off < 1e-5, "{length} long, side {s}: off by {off}");
        }
    }
}

#[path = "measure/clock.rs"]
mod clock;

/// The time each block takes, in microseconds: the mean, and the most any one
/// of them takes. What the machine was doing meanwhile is left out by going
/// round many times and keeping the least of each block's.
fn cost(c: &mut Convolver, block: usize) -> (f64, f64) {
    let mut noise = Noise(3);
    let round = 8_192 / block;
    let x = [noise.take(8_192), noise.take(8_192)];
    let mut out = [vec![0.0; block], vec![0.0; block]];
    let mut late = out.clone();
    let mut least = vec![f64::MAX; round];
    for turn in 0..90 {
        for (k, least) in least.iter_mut().enumerate() {
            let at = k * block;
            let [l, r] = &mut out;
            let [a, b] = &mut late;
            let began = clock::now();
            c.run(
                [&x[0][at..at + block], &x[1][at..at + block]],
                [l, r],
                [a, b],
            );
            let took = began.elapsed().as_secs_f64() * 1e6;
            // Until it is full there is less to do.
            if turn > 60 {
                *least = least.min(took);
            }
        }
    }
    let mean = least.iter().sum::<f64>() / round as f64;
    (mean, least.iter().copied().fold(0.0, f64::max))
}

/// ```text
/// cargo test -p applause-dsp --test convolution what_it_costs -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a measurement"]
fn what_it_costs() {
    let mut noise = Noise(5);
    for paths in [2, 4] {
        for seconds in [0.1, 2.0, 5.0, 10.0] {
            let n = (seconds * 48_000.0) as usize;
            let sides: Vec<Vec<f32>> = (0..paths).map(|_| noise.take(n)).collect();
            let sides: Vec<&[f32]> = sides.iter().map(|s| &s[..]).collect();
            for (plain, how) in [(false, "wide"), (true, "plain")] {
                let mut line = format!("{paths} paths {seconds:>4} s {how:>5}:");
                for block in [64, 128, 256] {
                    let mut c = Convolver::new(n);
                    if plain {
                        c = c.plain();
                    }
                    let inbox = Inbox::new();
                    give(&mut c, &inbox, &sides);
                    let (mean, worst) = cost(&mut c, block);
                    let budget = block as f64 / 48_000.0 * 1e6;
                    line += &format!(
                        "  {block}: mean {mean:5.1} us ({:.2} %), worst {worst:5.1} us ({:.2} %)",
                        100.0 * mean / budget,
                        100.0 * worst / budget
                    );
                }
                println!("{line}");
            }
        }
    }
}

/// ```text
/// cargo test -p applause-dsp --test convolution what_a_change_costs -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a measurement"]
fn what_a_change_costs() {
    let mut noise = Noise(7);
    for seconds in [2.0, 10.0] {
        let n = (seconds * 48_000.0) as usize;
        let sides: Vec<Vec<f32>> = (0..4).map(|_| noise.take(n)).collect();
        let each: Vec<&[f32]> = sides.iter().map(|s| &s[..]).collect();
        let began = clock::now();
        let ir = Arc::new(Ir::new(&each));
        println!(
            "four paths of {seconds} s: {:.0} ms to transform, {:.1} MB, and {:.1} MB for each that plays it",
            began.elapsed().as_secs_f64() * 1e3,
            ir.bytes() as f64 / 1e6,
            2.0 * 8.0 * n as f64 / 1e6,
        );
        let x = [noise.take(256), noise.take(256)];
        let mut out = [vec![0.0; 256], vec![0.0; 256]];
        let mut late = out.clone();
        // The same way over and over, for the least each block of it takes.
        let mut least = [[f64::MAX; 48]; 2];
        let inbox = Inbox::new();
        let mut c = Convolver::new(n);
        for turn in 0..40 {
            for (k, least) in least.iter_mut().enumerate() {
                if k == 1 {
                    inbox.put(Box::new(Parcel::new(ir.clone())));
                    c.receive(&inbox);
                }
                for least in least.iter_mut() {
                    let [l, r] = &mut out;
                    let [a, b] = &mut late;
                    let began = clock::now();
                    c.run([&x[0], &x[1]], [l, r], [a, b]);
                    // Once all of it is full.
                    if turn > 18 {
                        *least = least.min(began.elapsed().as_secs_f64() * 1e6);
                    }
                }
                while c.is_moving() {
                    let ([l, r], [a, b]) = (&mut out, &mut late);
                    c.run([&x[0], &x[1]], [l, r], [a, b]);
                }
            }
            // Begin again at the same place in its round.
            for _ in 0..8_192 / 256 {
                let ([l, r], [a, b]) = (&mut out, &mut late);
                c.run([&x[0], &x[1]], [l, r], [a, b]);
            }
        }
        for (what, least) in ["at one response", "between two"].iter().zip(&least) {
            let mean = least.iter().sum::<f64>() / least.len() as f64;
            let worst = least.iter().copied().fold(0.0, f64::max);
            println!("  {what}: 256 frames, mean {mean:.0} us, worst {worst:.0} us");
        }
    }
    // And how long one waits for it, the thread and all.
    for name in ["Large Hall", "Cathedral", "Guitar 4x12, Centre"] {
        let mut c = ready(RATE, &[]);
        let desk = c.takes_state().unwrap();
        let went = std::time::Instant::now();
        c.turn(p::SPACE, number(name));
        let mut block = [[0.0; 256]; 2];
        let [l, r] = &mut block;
        c.process(l, r, &[]);
        settle(&*desk);
        let first = went.elapsed().as_secs_f64() * 1e3;
        let went = std::time::Instant::now();
        while desk.waiting() == 0 && went.elapsed().as_secs() < 1 {
            c.turn(p::DECAY, 0.7);
            let [l, r] = &mut block;
            c.process(l, r, &[]);
        }
        settle(&*desk);
        let again = went.elapsed().as_secs_f64() * 1e3;
        println!("{name}: there after {first:.0} ms, and {again:.0} ms with another decay");
    }
}

mod measure;

use std::time::Duration;

use applause_dsp::effects::convolution::{self, param as p, spaces, Desk};
use applause_plugin::{Plugin, Recording, TakesState};
use measure::{db, peak, RATE};

/// Wait until it has what it was last asked for.
fn settle(desk: &dyn TakesState) {
    let began = std::time::Instant::now();
    while desk.waiting() > 0 {
        assert!(began.elapsed() < Duration::from_secs(60), "it never comes");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn number(space: &str) -> f32 {
    spaces::called(space).expect("there is one").number as f32
}

/// One that is set, and has its response.
fn ready(rate: f32, sets: &[(u32, f32)]) -> Box<dyn Plugin> {
    let mut c = convolution::make();
    c.prepare(rate, 512);
    for (id, v) in sets {
        c.set_param(*id, *v);
    }
    settle(&*c.takes_state().unwrap());
    c
}

fn through(c: &mut dyn Plugin, x: [&[f32]; 2], mut size: impl FnMut() -> usize) -> [Vec<f32>; 2] {
    let [mut l, mut r] = x.map(<[f32]>::to_vec);
    let mut at = 0;
    while at < l.len() {
        let m = size().min(l.len() - at);
        c.process(&mut l[at..at + m], &mut r[at..at + m], &[]);
        at += m;
    }
    [l, r]
}

/// A file somebody has loaded.
struct File(Vec<Vec<f32>>);

impl Recording for File {
    fn channels(&self) -> usize {
        self.0.len()
    }
    fn frames(&self) -> usize {
        self.0[0].len()
    }
    fn channel(&self, c: usize) -> &[f32] {
        self.0.get(c).map_or(&[], |c| c)
    }
}

/// One that plays `file`, and nothing but what comes of it.
fn playing(file: Vec<Vec<f32>>, sets: &[(u32, f32)]) -> Box<dyn Plugin> {
    let own = [
        (p::SPACE, spaces::OWN as f32),
        (p::MIX, 1.0),
        (p::TRIM, 0.0),
    ];
    let c = ready(RATE, &[&own, sets].concat());
    let desk = c.takes_state().unwrap();
    desk.put_sounds(&[Some(Arc::new(File(file)))]);
    desk.put_state(None);
    settle(&*desk);
    c
}

#[test]
fn a_file_of_ones_own_is_convolved_with_whichever_way_it_is_laid_out() {
    let mut noise = Noise(11);
    let long = 20_000;
    for channels in [1, 2, 4] {
        let mut file: Vec<Vec<f32>> = (0..channels).map(|_| noise.take(long)).collect();
        // So that nothing of it is faded out at the end.
        for side in &mut file {
            for (k, x) in side.iter_mut().enumerate() {
                *x *= (-(k as f32) / 700.0).exp();
            }
        }
        let x = [noise.take(30_000), noise.take(30_000)];
        let mut c = playing(file.clone(), &[]);
        let got = through(&mut *c, [&x[0], &x[1]], || 256);
        let mut gain = None;
        for s in 0..2 {
            let want: Vec<f64> = match channels {
                4 => {
                    let (a, b) = (direct(&x[0], &file[s]), direct(&x[1], &file[2 + s]));
                    a.iter().zip(&b).map(|(a, b)| a + b).collect()
                }
                n => direct(&x[s], &file[s % n]),
            };
            // It is put at a level of its own, the same on both sides.
            let (mut dot, mut all) = (0.0, 0.0);
            for (g, w) in got[s].iter().zip(&want) {
                (dot, all) = (dot + f64::from(*g) * w, all + w * w);
            }
            let g = *gain.get_or_insert(dot / all);
            let want: Vec<f64> = want.iter().map(|w| w * g).collect();
            let off = off(&got[s], &want);
            println!("{channels} channels, side {s}: {off:.1e}");
            assert!(off < 1e-4, "{channels} channels, side {s}: off by {off}");
        }
    }
}

#[test]
fn a_click_is_answered_in_the_sample_it_comes_in() {
    let mut file = vec![0.0; 3_000];
    file[0] = 1.0;
    file[2_500] = 0.1;
    let mut c = playing(vec![file], &[]);
    assert_eq!(c.latency(), 0);
    let mut x = vec![0.0; 4_000];
    x[777] = 1.0;
    let [l, _] = through(&mut *c, [&x, &x], || 64);
    let first = l.iter().position(|x| x.abs() > 1e-4);
    assert_eq!(first, Some(777));
    // And with a wait before it, that much later to the sample.
    let mut c = playing(vec![vec![1.0; 1]], &[(p::PRE_DELAY, 10.0)]);
    let [l, _] = through(&mut *c, [&x, &x], || 64);
    assert_eq!(l.iter().position(|x| x.abs() > 1e-4), Some(777 + 480));
}

/// What becomes of a steady sound of each of some pitches: how loud it is after.
fn answers(rate: f32, space: &str) -> Vec<f64> {
    let mut c = ready(rate, &[(p::SPACE, number(space)), (p::MIX, 1.0)]);
    let mut x = vec![0.0f32; (rate * 4.0) as usize];
    x[0] = 1.0;
    let [l, _] = through(&mut *c, [&x, &x], || 480);
    let each = (0..40).map(|k| 60.0 * 1.15f64.powi(k));
    each.map(|hz| {
        let step = std::f64::consts::TAU * hz / f64::from(rate);
        let (mut re, mut im) = (0.0, 0.0);
        for (k, l) in l.iter().enumerate() {
            let turn = step * k as f64;
            re += f64::from(*l) * turn.cos();
            im += f64::from(*l) * turn.sin();
        }
        f64::hypot(re, im)
    })
    .collect()
}

#[test]
fn it_is_the_same_place_at_every_rate() {
    for space in ["Medium Hall", "Guitar 1x12, Centre"] {
        let was = answers(RATE, space);
        let all: f64 = was.iter().map(|x| x * x).sum();
        for rate in [44_100.0, 88_200.0, 96_000.0, 192_000.0] {
            let is = answers(rate, space);
            let off: f64 = was.iter().zip(&is).map(|(a, b)| (a - b) * (a - b)).sum();
            let off = 10.0 * (off / all).log10();
            println!("{space} at {rate}: {off:.1} dB off");
            assert!(off < -30.0, "{space} at {rate}: {off} dB off");
            let mut c = ready(rate, &[(p::SPACE, number(space)), (p::MIX, 1.0)]);
            assert_eq!(c.latency(), 0);
            let [l, _] = through(&mut *c, [&[1.0; 64], &[1.0; 64]], || 64);
            assert!(
                l[..8].iter().any(|x| *x != 0.0),
                "{space} is late at {rate}"
            );
        }
    }
}

#[test]
fn the_size_of_the_blocks_does_not_change_a_bit_of_it() {
    let sets = [
        (p::SPACE, number("Live Room")),
        (p::DECAY, 1.4),
        (p::PRE_DELAY, 13.0),
        (p::LOW_CUT, 120.0),
        (p::HIGH_CUT, 7_000.0),
        (p::WIDTH, 1.4),
        (p::SWAY, 0.7),
        (p::DUCK, 9.0),
        (p::MIX, 0.6),
    ];
    let mut noise = Noise(5);
    // Something, nothing for long enough to rest, and something again.
    let mut x = [noise.take(20_000), noise.take(20_000)];
    for side in &mut x {
        side.resize(400_000, 0.0);
        side.extend(noise.take(20_000));
    }
    let with = |size: &mut dyn FnMut() -> usize| {
        let mut c = ready(RATE, &sets[..]);
        through(&mut *c, [&x[0], &x[1]], size)
    };
    let one = with(&mut || 512);
    let mut any = Noise(9);
    for (name, other) in [
        ("sixty-four", with(&mut || 64)),
        ("any", with(&mut || 1 + any.below(512))),
        ("one", with(&mut || 1)),
    ] {
        for s in 0..2 {
            let differs = |k: &usize| one[s][*k].to_bits() != other[s][*k].to_bits();
            let first = (0..one[s].len()).find(|k| x[s][*k] != 0.0 && differs(k));
            assert_eq!(first, None, "blocks of {name}");
            // When exactly it goes to sleep may depend on them: long after
            // anything can be heard.
            let apart = one[s].iter().zip(&other[s]).map(|(a, b)| (a - b).abs());
            assert!(apart.fold(0.0, f32::max) < 1e-9, "blocks of {name}");
        }
    }
}

#[test]
fn wide_registers_make_no_difference() {
    let mut noise = Noise(2);
    let sides: Vec<Vec<f32>> = (0..4).map(|_| noise.take(50_000)).collect();
    let sides: Vec<&[f32]> = sides.iter().map(|s| &s[..]).collect();
    let x = [noise.take(40_000), noise.take(40_000)];
    let all = [false, true].map(|plain| {
        let mut c = Convolver::new(60_000);
        if plain {
            c = c.plain();
        }
        give(&mut c, &Inbox::new(), &sides);
        run(&mut c, [&x[0], &x[1]], || 256)
    });
    assert!(all[0] == all[1]);
}

/// How sudden the most sudden thing in `x` is: the fourth difference, which for
/// a low tone is nothing and for a step of one is six.
fn sudden(x: &[f32]) -> f64 {
    let fourth = |w: &[f32]| {
        let w = [w[0], w[1], w[2], w[3], w[4]].map(f64::from);
        (w[0] - 4.0 * w[1] + 6.0 * w[2] - 4.0 * w[3] + w[4]).abs()
    };
    x.windows(5).map(fourth).fold(0.0, f64::max)
}

#[test]
fn another_response_comes_in_without_a_click() {
    // A low tone goes in, so a low tone comes out, whichever it is.
    let tone = measure::tone(180.0, 0.5, 48_000 * 6);
    for (what, id, to) in [
        ("another space", p::SPACE, number("Bright Plate")),
        ("a longer decay", p::DECAY, 2.0),
        ("a larger size", p::SIZE, 1.6),
        ("a speaker", p::SPACE, number("Telephone")),
        ("the other way round", p::REVERSE, 1.0),
        ("a wait before it", p::PRE_DELAY, 90.0),
    ] {
        let mut c = ready(RATE, &[(p::SPACE, number("Chapel")), (p::MIX, 1.0)]);
        let desk = c.takes_state().unwrap();
        let mut out = Vec::new();
        for (k, block) in tone.chunks(256).enumerate() {
            let (mut l, mut r) = (block.to_vec(), block.to_vec());
            if k == 560 {
                c.turn(id, to);
            }
            c.process(&mut l, &mut r, &[]);
            if k >= 560 {
                settle(&*desk);
            }
            out.extend(l);
        }
        // After three seconds in it is steady, and at the end it is again.
        let at = 560 * 256;
        let (before, after) = (&out[at - 24_000..at], &out[out.len() - 24_000..]);
        let between = &out[at..at + 48_000];
        let level = f64::from(peak(before).max(peak(after)));
        let [a, b, c] = [before, between, after].map(|x| db((sudden(x) / level) as f32));
        println!("{what}: {a:.0} dB, then {b:.0}, then {c:.0}");
        assert!(b < -80.0, "{what}: {b} dB");
        let made = off(
            after,
            &before.iter().map(|x| f64::from(*x)).collect::<Vec<_>>(),
        );
        assert!(made > 0.01, "{what} made no difference");
    }
}

#[test]
fn it_ends_and_then_costs_nothing() {
    let mut c = ready(RATE, &[(p::SPACE, number("Cathedral")), (p::MIX, 1.0)]);
    let mut noise = Noise(4);
    let burst = noise.take(24_000);
    let _ = through(&mut *c, [&burst, &burst], || 256);
    let nothing = vec![0.0; 256];
    let play = |c: &mut dyn Plugin, blocks: usize| {
        let began = clock::now();
        let mut most = 0.0f32;
        for _ in 0..blocks {
            let (mut l, mut r) = (nothing.clone(), nothing.clone());
            c.process(&mut l, &mut r, &[]);
            most = most.max(peak(&l)).max(peak(&r));
        }
        (most, began.elapsed().as_secs_f64() / blocks as f64 * 1e6)
    };
    let (tail, busy) = play(&mut *c, 375);
    assert!(tail > 1e-3, "two seconds on it still sounds");
    play(&mut *c, 1_900);
    let (rest, idle) = play(&mut *c, 1_000);
    println!("{busy:.1} us a block while it sounds, {idle:.2} us at rest");
    assert_eq!(rest, 0.0);
    assert!(idle < busy / 8.0, "{idle} us at rest, {busy} before");
}

#[test]
fn a_file_that_is_missing_leaves_the_sound_as_it_was_and_nothing_with_it() {
    let own = [(p::SPACE, spaces::OWN as f32), (p::MIX, 0.5)];
    let mut c = ready(RATE, &own);
    let desk = c.takes_state().unwrap();
    desk.put_sounds(&[None]);
    desk.put_state(Some(b"nonsense"));
    settle(&*desk);
    let x = Noise(6).take(4_000);
    let [l, _] = through(&mut *c, [&x, &x], || 128);
    assert!(l.iter().zip(&x).all(|(l, x)| *l == 0.5 * x));
    let desk = desk.any().and_then(|d| d.downcast_ref::<Desk>()).unwrap();
    assert!(!desk.has_file());
}

/// How loud a chord with a beat under it is, in LUFS.
fn loud(l: &[f32], r: &[f32]) -> f32 {
    let mut meter = applause_dsp::LoudnessMeter::new();
    meter.prepare(RATE);
    l.iter().zip(r).for_each(|(l, r)| meter.push(*l, *r));
    meter.lufs_integrated()
}

/// Ten seconds of something to put them on: chords in saws, a bass, and a
/// click and a thump twice a second.
fn music() -> [Vec<f32>; 2] {
    let n = 48_000 * 10;
    let mut noise = Noise(8);
    let mut out = [vec![0.0f32; n], vec![0.0f32; n]];
    for k in 0..n {
        let t = k as f32 / RATE;
        let root = [110.0, 87.3, 130.8, 98.0][(t / 2.5) as usize % 4];
        let saw = |hz: f32| 2.0 * (hz * t).fract() - 1.0;
        let since = (t * 2.0).fract() / 2.0;
        let hit = noise.next() * (-since * 60.0).exp() * 0.25
            + (50.0 * std::f32::consts::TAU * since).sin() * (-since * 14.0).exp() * 0.35;
        let chord = [2.0, 2.52, 3.0, 4.03].map(|by| saw(root * by));
        let bass = (root * 0.5 * std::f32::consts::TAU * t).sin() * 0.15;
        out[0][k] = 0.05 * (chord[0] + chord[1] + 0.5 * chord[2]) + hit + bass;
        out[1][k] = 0.05 * (chord[0] + chord[3] + 0.5 * chord[2]) + hit + bass;
    }
    out
}

/// And one with nothing under it: plucked chords in the middle of the keyboard,
/// where a loudspeaker has all it has. As high as 6 dB under the top.
fn chords() -> [Vec<f32>; 2] {
    let n = 48_000 * 6;
    let mut out = [vec![0.0f32; n], vec![0.0f32; n]];
    for k in 0..n {
        let t = k as f32 / RATE;
        let root = [220.0, 174.6, 261.6][(t / 1.5) as usize % 3];
        let since = t % 1.5;
        for (j, by) in [1.0f32, 1.26, 1.5, 2.0].iter().enumerate() {
            let partial = |h: u32| {
                let turns = root * by * h as f32 * since;
                let fades = (-since * (2.0 + h as f32)).exp() / h as f32;
                (std::f32::consts::TAU * turns).sin() * fades
            };
            let x: f32 = (1..10).map(partial).sum();
            let across = j as f32 / 3.0;
            out[0][k] += x * (1.0 - 0.6 * across);
            out[1][k] += x * (0.4 + 0.6 * across);
        }
    }
    let by = 0.5 / peak(&out[0]).max(peak(&out[1]));
    out.iter_mut().flatten().for_each(|x| *x *= by);
    out
}

/// What cuts away the bottom cannot be as loud on everything: it is so on the
/// mean of two very different things, and clips on neither.
#[test]
fn every_preset_is_as_loud_as_what_it_is_put_on() {
    let on = [music(), chords()];
    let was = [0, 1].map(|k| loud(&on[k][0], &on[k][1]));
    let mut wrong = Vec::new();
    for preset in convolution::presets() {
        let [a, b] = [0, 1].map(|k| {
            let mut c = ready(RATE, &preset.sets);
            let [l, r] = through(&mut *c, [&on[k][0], &on[k][1]], || 256);
            (loud(&l, &r) - was[k], db(peak(&l).max(peak(&r))))
        });
        let mean = 0.5 * (a.0 + b.0);
        println!(
            "{:<24} {:>5.1} and {:>5.1} LU, mean {mean:>5.1}, peaks {:>5.1} and {:>5.1} dB",
            preset.name, a.0, b.0, a.1, b.1
        );
        if mean.abs() > 1.1 || a.1.max(b.1) > 0.0 {
            wrong.push((preset.name, mean, a, b));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
