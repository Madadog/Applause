//! A keyboard that is played by a list of what happens when, and what is read
//! off what comes out: for the tests of the electric piano and the organ.

#![allow(dead_code)]

use applause_dsp::shelf::Preset;
use applause_dsp::LoudnessMeter;
use applause_plugin::{NoteEvent, Plugin, SongPosition};

pub const RATE: f32 = 48_000.0;

/// What happens, in seconds.
#[derive(Clone, Copy, Debug)]
pub enum Do {
    On(u8, f32),
    Off(u8),
    Cc(u8, u8),
    Bend(i16),
    Set(u32, f32),
}
pub use Do::{Bend, Cc, Off, On, Set};

/// How it is played: at which rate, in blocks of which sizes, and from which
/// sample of a song, if there is one.
#[derive(Clone, Copy)]
pub struct How {
    pub rate: f32,
    pub blocks: &'static [usize],
    pub song: Option<i64>,
}

impl Default for How {
    fn default() -> Self {
        How {
            rate: RATE,
            blocks: &[256],
            song: None,
        }
    }
}

/// `seconds` of it, both sides.
pub fn play(
    p: &mut dyn Plugin,
    sets: &[(u32, f32)],
    what: &[(f32, Do)],
    seconds: f32,
    how: How,
) -> [Vec<f32>; 2] {
    for &(id, v) in sets {
        p.set_param(id, v);
    }
    p.prepare(how.rate, 512);
    let n = (seconds * how.rate) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let mut what: Vec<(usize, Do)> = what
        .iter()
        .map(|(t, d)| ((t * how.rate).round() as usize, *d))
        .collect();
    what.sort_by_key(|w| w.0);
    let (mut at, mut next, mut turn) = (0, 0, 0);
    while at < n {
        let mut to = (at + how.blocks[turn % how.blocks.len()]).min(n);
        turn += 1;
        // What is set is set between blocks, so a block ends there.
        let set = what[next..].iter().find(|w| matches!(w.1, Set(..)));
        if let Some(&(when, Set(id, v))) = set {
            if when <= at {
                p.set_param(id, v);
                let here = what[next..].iter().position(|w| matches!(w.1, Set(..)));
                what.remove(next + here.unwrap());
                continue;
            }
            to = to.min(when);
        }
        let mut events = Vec::new();
        while next < what.len() && what[next].0 < to {
            let frame = (what[next].0 - at.min(what[next].0)) as u32;
            events.push(match what[next].1 {
                On(pitch, velocity) => NoteEvent::On {
                    frame,
                    pitch,
                    velocity,
                    channel: 0,
                },
                Off(pitch) => NoteEvent::Off { frame, pitch, channel: 0 },
                Cc(controller, value) => NoteEvent::Cc {
                    frame,
                    controller,
                    value,
                    channel: 0,
                },
                Bend(value) => NoteEvent::PitchBend { frame, value, channel: 0 },
                Set(..) => unreachable!("a block ends there"),
            });
            next += 1;
        }
        if let Some(song) = how.song {
            p.set_song(&[position(song + at as i64, how.rate)]);
        }
        p.process(&mut l[at..to], &mut r[at..to], &events);
        at = to;
    }
    [l, r]
}

fn position(sample: i64, rate: f32) -> SongPosition {
    SongPosition {
        frame: 0,
        playing: true,
        recording: false,
        sample,
        beat: sample as f64 / f64::from(rate) * 2.0,
        tempo: 120.0,
        meter: (4, 4),
        bar: 0,
        bar_start: 0.0,
        looping: None,
    }
}

/// How much of `x` is at `hz`, and where it is on its way round.
pub fn part(x: &[f32], hz: f64, rate: f32) -> (f64, f64) {
    through(x, hz, rate, [1.0, -1.0, 0.0, 0.0])
}

/// The same through a window of these cosines.
fn through(x: &[f32], hz: f64, rate: f32, window: [f64; 4]) -> (f64, f64) {
    let n = x.len() as f64;
    let w = std::f64::consts::TAU * hz / f64::from(rate);
    let (mut re, mut im) = (0.0, 0.0);
    for (k, &x) in x.iter().enumerate() {
        let turn = std::f64::consts::TAU * k as f64 / n;
        let much: f64 = (0..4).map(|c| window[c] * (turn * c as f64).cos()).sum();
        let much = much * f64::from(x);
        re += much * (w * k as f64).cos();
        im -= much * (w * k as f64).sin();
    }
    (2.0 * re.hypot(im) / n, im.atan2(re))
}

/// What the tone in `x` near `hz` is really at: from how far on it is a little
/// later than it would be. Blackman and Harris's window, so that what is an
/// octave off and much louder is not in it.
pub fn pitch(x: &[f32], hz: f64, rate: f32) -> f64 {
    let later = (0.02 * rate) as usize;
    let n = x.len() - later;
    let mut hz = hz;
    const NARROW: [f64; 4] = [0.35875, -0.48829, 0.14128, -0.01168];
    for _ in 0..3 {
        let (_, a) = through(&x[..n], hz, rate, NARROW);
        let (_, b) = through(&x[later..], hz, rate, NARROW);
        let due = std::f64::consts::TAU * hz * later as f64 / f64::from(rate);
        let turn = (b - a - due) / std::f64::consts::TAU;
        hz += (turn - turn.round()) * f64::from(rate) / later as f64;
    }
    hz
}

pub fn cents(hz: f64, of: f64) -> f64 {
    1200.0 * (hz / of).log2()
}

pub fn key_hz(key: u8) -> f64 {
    440.0 * ((f64::from(key) - 69.0) / 12.0).exp2()
}

pub fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

pub fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|x| f64::from(x * x)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, x| m.max(x.abs()))
}

/// From `from` to `to`, in seconds.
pub fn cut(x: &[f32], from: f32, to: f32, rate: f32) -> &[f32] {
    &x[(from * rate) as usize..((to * rate) as usize).min(x.len())]
}

/// The sharpest corner in it: what a click is.
pub fn corner(x: &[f32]) -> f32 {
    let of = |w: &[f32]| (w[2] - 2.0 * w[1] + w[0]).abs();
    x.windows(3).fold(0.0, |m, w| m.max(of(w)))
}

/// Where the middle of what is in `x` is, in hertz, by power.
pub fn middle(x: &[f32], rate: f32) -> f64 {
    let (mut sum, mut all) = (0.0, 0.0);
    let n = 1024.min(x.len());
    for k in 1..n / 2 {
        let hz = k as f64 * f64::from(rate) / n as f64;
        let mut power = 0.0;
        for x in x.chunks_exact(n) {
            power += part(x, hz, rate).0.powi(2);
        }
        sum += hz * power;
        all += power;
    }
    sum / all
}

/// The loudest 400 ms of a chord of four in the middle of the keyboard, in
/// LUFS, and its highest peak in dB.
pub fn chord(p: &mut dyn Plugin, preset: &Preset) -> (f32, f64) {
    let what: Vec<(f32, Do)> = [48, 55, 60, 64].map(|k| (0.0, On(k, 0.8))).to_vec();
    let [l, r] = play(p, &preset.sets, &what, 2.0, How::default());
    let mut meter = LoudnessMeter::new();
    meter.prepare(RATE);
    let mut most = f32::MIN;
    for (k, (l, r)) in l.iter().zip(&r).enumerate() {
        meter.push(*l, *r);
        if k % 4_800 == 4_799 {
            most = most.max(meter.lufs());
        }
    }
    (most, db(f64::from(peak(&l).max(peak(&r)))))
}

/// How loud a chord of any instrument's sound is to be: as the synth's are.
pub const CHORD: f32 = -17.0;
