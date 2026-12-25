//! **Aliasing, measured.**
//!
//! What is right is the chip's own output, sampled infinitely often, with
//! everything above hearing taken out. For anything that repeats that is easy
//! to say exactly: energy at the multiples of its pitch, and nowhere else. So
//! a tone is played at a pitch that fits a whole number of times into a
//! transform, and whatever is found between its harmonics, up to 20 kHz, came
//! from above and folded.

use super::super::edge::Kernel;
use super::super::sid::Joined;
use super::super::tone::{pair, Gain, Link, Meeting, Table, Tone, Wave};
use crate::fft::Fft;

const N: usize = 32_768;
const SR: f64 = 44_100.0;

/// The power at each frequency of `N` samples of something that repeats in
/// them.
pub fn power(y: &[f32]) -> Vec<f64> {
    let mut re: Vec<f32> = y[y.len() - N..].to_vec();
    let mut im = vec![0.0; N];
    Fft::new(N).forward(&mut re, &mut im);
    (0..N / 2)
        .map(|k| f64::from(re[k]).powi(2) + f64::from(im[k]).powi(2))
        .collect()
}

/// How far what is between the harmonics of the `m`th bin is below what is on
/// them, in decibels, up to `top` hertz.
fn stray(y: &[f32], m: usize, top: f64) -> f64 {
    let p = power(y);
    let last = (top / SR * N as f64) as usize;
    let (mut on, mut off) = (0.0, 0.0);
    for (k, p) in p.iter().enumerate().take(last).skip(1) {
        match k % m {
            0 => on += p,
            _ => off += p,
        }
    }
    10.0 * ((off + 1e-30) / on).log10()
}

/// A pitch that goes round an odd number of times in `N` samples, so that what
/// folds lands between its harmonics: the bin, and the phase to count by.
fn fitting(hz: f64) -> (usize, u32) {
    let m = ((hz / SR * N as f64 / 2.0) as usize * 2 + 1).max(3);
    (m, (m << 17) as u32)
}

/// Draw `N` samples and a bit, in stretches of 32.
fn drawn(mut draw: impl FnMut(usize, &mut [f32])) -> Vec<f32> {
    let mut y = vec![0.0; N + 4096];
    for chunk in y.chunks_mut(32) {
        draw(chunk.len(), chunk);
    }
    y
}

const LOUD: Gain = Gain {
    base: 0.5,
    grow: 0.0,
    since: 0,
    lift: 0.0,
};

fn alone(wave: impl Fn(u32) -> Wave<'static>, hz: f64) -> f64 {
    let (m, inc) = fitting(hz);
    let mut t = Tone::SILENT;
    let y = drawn(|n, out| {
        t.run(Kernel::get(), n, inc, wave(inc), LOUD);
        t.take(n, out);
    });
    stray(&y, m, 20_000.0)
}

const ROW: [f64; 12] = [
    33.0, 55.0, 110.0, 220.0, 440.0, 880.0, 1760.0, 2500.0, 3520.0, 5000.0, 7040.0, 9999.0,
];

fn leak(t: Table) -> &'static Table {
    Box::leak(Box::new(t))
}

/// The worst of a row of pitches; the row itself goes to the terminal.
fn row(name: &str, each: impl Fn(f64) -> f64) -> f64 {
    let all: Vec<f64> = ROW.iter().map(|hz| each(*hz)).collect();
    let text: String = all.iter().map(|db| format!("{db:7.1}")).collect();
    println!("{name:24}{text}");
    all.into_iter().fold(f64::MIN, f64::max)
}

#[test]
fn no_oscillator_aliases_at_any_pitch() {
    let j = Joined::get();
    let noise = |n: usize| {
        let mut dice = 12345u32;
        let all: Vec<f32> = (0..n)
            .map(|_| {
                dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (dice >> 28) as f32 / 7.5 - 1.0
            })
            .collect();
        all
    };
    let steps = |t: &'static Table| move |inc| Wave::Steps(t.at(inc));
    let saw = leak({
        let mut t = Table::default();
        t.slopes(&[(-1.0, 2.0)]);
        t
    });
    let tri = leak({
        let mut t = Table::default();
        t.slopes(&[(1.0, -2.0), (-1.0, 2.0)]);
        t
    });
    let four = leak(Table::of(
        &(0..32)
            .map(|k| if k < 16 { 15 - k } else { k - 16 })
            .map(|y| y as f32 / 7.5 - 1.0)
            .collect::<Vec<_>>(),
        false,
    ));
    let rough = leak(Table::of(&noise(32), false));
    let long = leak(Table::of(&noise(256), false));
    let bent = leak(Table::of(&noise(32), true));
    let pulse = |duty: f64| {
        move |_| Wave::Pulse {
            width: (duty * 4_294_967_296.0) as u32,
            grow: 0,
        }
    };
    let half = 1u32 << 31;
    let worst = [
        row("pulse 50%", |hz| alone(pulse(0.5), hz)),
        row("pulse 12.5%", |hz| alone(pulse(0.125), hz)),
        row("pulse 1%", |hz| alone(pulse(0.01), hz)),
        row("smooth saw", |hz| alone(steps(saw), hz)),
        row("smooth triangle", |hz| alone(steps(tri), hz)),
        row("4-bit triangle", |hz| alone(steps(four), hz)),
        row("32 steps anyhow", |hz| alone(steps(rough), hz)),
        row("32 anyhow, smoothed", |hz| alone(steps(bent), hz)),
        row("256 steps anyhow", |hz| alone(steps(long), hz)),
        row("triangle + saw", |hz| alone(steps(&j.tri_saw), hz)),
        row("pulse + triangle", |hz| {
            alone(|i| Wave::Gated(j.pulse_tri.at(i), half), hz)
        }),
        row("pulse + saw", |hz| {
            alone(|i| Wave::Gated(j.pulse_saw.at(i), half), hz)
        }),
    ];
    for db in worst {
        assert!(db < -70.0, "{db}");
    }
}

/// Two oscillators whose pitches are 3 and 2 of something: the whole repeats
/// with that.
fn two(link: Link, wave: Wave<'static>, other: Wave<'static>, hz: f64) -> f64 {
    let (m, inc) = fitting(hz / 2.0);
    let (mut a, mut b) = (Tone::SILENT, Tone::SILENT);
    let y = drawn(|n, out| {
        let parts = ((wave, inc * 3, LOUD), (other, inc * 2, Gain::default()));
        pair(Kernel::get(), n, (&mut a, parts.0), (&mut b, parts.1), link);
        a.take(n, out);
        b.take(n, out);
    });
    stray(&y, m, 20_000.0)
}

#[test]
fn nor_do_two_that_restart_ring_or_gate_each_other() {
    let saw = leak({
        let mut t = Table::default();
        t.slopes(&[(-1.0, 2.0)]);
        t
    });
    let tri = leak({
        let mut t = Table::default();
        t.slopes(&[(1.0, -2.0), (-1.0, 2.0)]);
        t
    });
    let ramp = leak(Table::of(
        &(0..16)
            .map(|k| 2.0 * 10f32.powf(-0.15 * k as f32) - 1.0)
            .collect::<Vec<_>>(),
        false,
    ));
    let half = Wave::Pulse {
        width: 1 << 31,
        grow: 0,
    };
    let s = |t: &'static Table| Wave::Steps(t.at(1));
    let sync = Link {
        sync: true,
        kind: Meeting::Apart,
    };
    let ring = Link {
        sync: false,
        kind: Meeting::Ring,
    };
    let through = Link {
        sync: false,
        kind: Meeting::Through,
    };
    let worst = [
        row("saw, restarted", |hz| two(sync, s(saw), s(saw), hz)),
        row("pulse, restarted", |hz| two(sync, half, half, hz)),
        row("triangle, restarted", |hz| two(sync, s(tri), half, hz)),
        row("triangle, rung", |hz| two(ring, s(tri), s(tri), hz)),
        row("pulse, rung", |hz| two(ring, half, half, hz)),
        row("pulse through envelope", |hz| {
            two(through, half, s(ramp), hz)
        }),
    ];
    for db in worst {
        assert!(db < -70.0, "{db}");
    }
}
